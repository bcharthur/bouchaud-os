/*
 * updated -- the Bouchaud update agent, ring 3 (BOUCHAUD_UPDATED_V1).
 *
 * Supervised by serviced like any service (hello/ready, ping/pong, stop). It
 * owns NO ambient authority. Its two bootstrap handles:
 *
 *   [0] its control channel                 READ | WRITE | WAIT
 *   [1] an update capability                INSPECT | UPDATE_INSTALL
 *       (no UPDATE_HEALTH: updated can write the INACTIVE slot and declare a
 *        candidate, it can never declare a boot healthy; no DUP/TRANSFER:
 *        it cannot hand the capability on)
 *
 * The kernel mechanism behind UPDATE_INSTALL accepts exactly three steps:
 *   begin(target)   target must be neither the running nor the active slot
 *   write(off,buf)  only inside the target slot's partition
 *   finish(sha,len) flush, read back, SHA-256 must match -> Candidate{N}
 *
 * Pending update, shipped inside the running system by the release pipeline:
 *   /update/manifest      the CANONICAL signed manifest (system/update-core
 *                         src/manifeste.rs): version, image_sha256,
 *                         image_octets, essais
 *   /update/manifest.sig  its 64-byte Ed25519 signature
 *   /update/manifest.sig-pq  its ML-DSA-65 signature, if the release has one
 *   /update/system.img    the slot image the manifest names
 *   /update/selftest      (bench only) also exercise every refusal
 * Two verdicts, both decided by the KERNEL, never by this agent:
 *   SIGNATURE TRUSTED  at begin (a compiled-in release key verifies the
 *                      manifest bytes), and
 *   HASH VALID         at finish (the slot read back from disk matches what
 *                      the signed manifest names).
 */
#include "bouchaud/sdk.h"

#define KEY_CONTROL 1
/* 64 KiB: the first reads of a lazily materialised ramdisk file are slow
 * under TCG; at 256 KiB one read+write exceeded the supervisor's heartbeat
 * tolerance (4 x 250 ms) and updated was killed twice before converging
 * (QEMU bench mise-a-jour). The tolerance is not changed: the step is. */
#define CHUNK       (64 * 1024)
#define MANIFEST    "/update/manifest"
#define SIGNATURE   "/update/manifest.sig"
#define SIGNATURE_PQ "/update/manifest.sig-pq"
#define IMAGE       "/update/system.img"
#define SELFTEST    "/update/selftest"
/* BOUCHAUD_OTA_V1: a release STAGED by the OTA agent after boot. The image
 * comes in parts (a RAMFS file is capped at 64 MiB): system.img.part000,
 * part001, ... read back to back as ONE stream; the signed manifest's digest
 * still covers the whole image. `pret` is written last, by the agent. */
#define PRET        "/update/pret"
/* Bench witness (revue #308): the FIRST OTA install is made to fail at
 * finish (wrong digest, refused by the kernel); the agent must offer the
 * release again and updated must still be watching. */
#define TEMOIN_ECHEC_OTA "/update/temoin-echec-premier"
#define PARTIE      "/update/system.img.part"
/* Bench only (BOUCHAUD_UPDATED_MORTS_V1): die on purpose, once in the middle
 * of the writes, once in the middle of the read-back; the third instance
 * checks it inherited nothing. The count lives in /tmp (RAM, this boot). */
#define SELFTEST_MORT "/update/selftest-mort"
#define MORTS         "/tmp/updated-morts"

static bo_handle_t control, cap;
static int morts;              /* deliberate deaths so far (bench only) */
static int mort_voulue;

/* ---- measurements (published, never thresholded) ------------------------ */
#define MESURES 2048
static bo_u32 m_lecture[MESURES], m_ecriture[MESURES], m_verif[MESURES];
static int n_lecture, n_ecriture, n_verif;
static bo_u64 dernier_service, ecart_service_max;

static void note(bo_u32 *t, int *n, bo_u64 ns) { if (*n < MESURES) t[(*n)++] = (bo_u32)(ns / 1000); }

static void trie(bo_u32 *t, int n)
{
    int i, j;
    for (i = 1; i < n; i++) { bo_u32 v = t[i]; for (j = i; j > 0 && t[j - 1] > v; j--) t[j] = t[j - 1]; t[j] = v; }
}

static void publie(const char *nom, bo_u32 *t, int n)
{
    struct bo_line l;
    trie(t, n);
    bo_line_begin(&l);
    bo_line_str(&l, "UPDATED_MESURE");
    bo_line_str(&l, " etape="); bo_line_str(&l, nom);
    bo_line_kv(&l, "n", n);
    bo_line_kv(&l, "p50_us", n ? t[(n - 1) / 2] : 0);
    bo_line_kv(&l, "p95_us", n ? t[(n - 1) * 95 / 100] : 0);
    bo_line_kv(&l, "max_us", n ? t[n - 1] : 0);
    bo_line_end(&l);
}

static int lit_morts(void)
{
    char c = '0';
    bo_i64 fd = bo_posix_open(MORTS, 0);
    if (fd < 0) return 0;
    if (bo_posix_read(fd, &c, 1) != 1) c = '0';
    bo_posix_close(fd);
    return c - '0';
}

static void meurt_volontairement(const char *ou)
{
    char c = (char)('0' + morts + 1);
    bo_i64 fd = bo_posix_open(MORTS, 0x241 /* O_WRONLY|O_CREAT|O_TRUNC */);
    struct bo_line l;
    if (fd >= 0) { bo_posix_write(fd, &c, 1); bo_posix_close(fd); }
    bo_line_begin(&l);
    bo_line_str(&l, "UPDATED_MORT_VOLONTAIRE pendant=");
    bo_line_str(&l, ou);
    bo_line_kv(&l, "instance", morts + 1);
    bo_line_end(&l);
    *(volatile int *)0 = 0x0b0b;   /* a real fault, killed by the kernel */
}
static bo_handle_t ws;
static int failures;
static char chunk[CHUNK];

static int prefix(const char *s, bo_usize n, const char *p)
{
    bo_usize i = 0;
    while (p[i]) { if (i >= n || s[i] != p[i]) return 0; i++; }
    return 1;
}

static bo_usize put(char *d, bo_usize at, bo_usize cap_, const char *s, bo_usize n)
{
    bo_usize i;
    for (i = 0; i < n && at < cap_; i++) d[at++] = s[i];
    return at;
}

static bo_usize put_u64(char *d, bo_usize at, bo_usize cap_, bo_u64 v)
{
    char t[24]; int i = 24;
    if (!v) t[--i] = '0';
    while (v) { t[--i] = (char)('0' + v % 10); v /= 10; }
    return put(d, at, cap_, t + i, (bo_usize)(24 - i));
}

/* Answer the supervisor without blocking: called between every chunk, so a
 * long install never looks like a hang. Returns 0 when asked to stop. */
static int arret_demande;   /* sticky: a stop seen anywhere ends the work */

static int serve_control(bo_u64 timeout_ns)
{
    struct bo_wait_event ev[1];
    if (arret_demande) return 0;
    {
        bo_u64 t = (bo_u64)bo_time_now_ns();
        if (dernier_service && t - dernier_service > ecart_service_max) ecart_service_max = t - dernier_service;
        dernier_service = t;
    }
    struct bo_recv_meta meta;
    char in[128], out[160];
    bo_i64 n = bo_waitset_wait(ws, ev, 1, timeout_ns), got;
    bo_usize len = 0;
    if (n <= 0) return 1;
    got = bo_channel_recv(control, in, sizeof(in), 0, 0, &meta);
    if (got == -BO_E_PEER_CLOSED) { arret_demande = 1; return 0; }
    if (got < 0) return 1;
    if (prefix(in, (bo_usize)got, "ping ")) {
        len = put(out, 0, sizeof(out), "pong ", 5);
        len = put(out, len, sizeof(out), in + 5, (bo_usize)got - 5);
        len = put(out, len, sizeof(out), " ", 1);
        len = put_u64(out, len, sizeof(out), (bo_u64)bo_handle_count());
        len = put(out, len, sizeof(out), " ", 1);
        len = put_u64(out, len, sizeof(out), (bo_u64)bo_time_now_ns());
    } else if (prefix(in, (bo_usize)got, "hello ")) {
        len = put(out, 0, sizeof(out), "ready ", 6);
        len = put(out, len, sizeof(out), in + 6, (bo_usize)got - 6);
    } else if (prefix(in, (bo_usize)got, "stop")) {
        (void)bo_channel_send(control, "bye", 3, 0, 0);
        arret_demande = 1;
        return 0;
    } else {
        len = put(out, 0, sizeof(out), "error", 5);
    }
    bo_channel_send(control, out, len, 0, 0);
    return 1;
}

static void check(const char *what, int ok, bo_i64 detail)
{
    struct bo_line l;
    bo_line_begin(&l);
    bo_line_str(&l, ok ? "[UPDATED] ok   " : "[UPDATED] FAIL ");
    bo_line_str(&l, what);
    bo_line_kv(&l, "detail", detail);
    bo_line_end(&l);
    if (!ok) failures++;
}

/* ---- manifest ------------------------------------------------------------ */

struct manifest {
    char   image[128];
    bo_u64 bytes;
    bo_u8  sha256[32];
    bo_u64 attempts;
    int    selftest;
    int    has_sha;
    char   raw[1024];          /* the exact signed bytes */
    bo_usize raw_len;
    bo_u8  sig[64];
    bo_u8  sig_pq[BO_SIG_PQ];
    int    a_pq;
};

static int hexval(char c)
{
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    return -1;
}

static int parse_manifest(struct manifest *m)
{
    bo_i64 fd = bo_posix_open(MANIFEST, 0), n;
    bo_usize i = 0, k;
    const char *img = IMAGE;
    if (fd < 0) return 0;
    n = bo_posix_read(fd, m->raw, sizeof(m->raw));
    bo_posix_close(fd);
    if (n <= 0 || n >= (bo_i64)sizeof(m->raw)) return -1;
    m->raw_len = (bo_usize)n;
    fd = bo_posix_open(SIGNATURE, 0);
    if (fd < 0 || bo_posix_read(fd, m->sig, 64) != 64) { if (fd >= 0) bo_posix_close(fd); return -1; }
    bo_posix_close(fd);
    fd = bo_posix_open(SIGNATURE_PQ, 0);
    m->a_pq = 0;
    if (fd >= 0) { m->a_pq = bo_posix_read(fd, m->sig_pq, BO_SIG_PQ) == BO_SIG_PQ; bo_posix_close(fd); }
    fd = bo_posix_open(SELFTEST, 0);
    if (fd >= 0) { m->selftest = 1; bo_posix_close(fd); }
    for (k = 0; img[k] && k + 1 < sizeof(m->image); k++) m->image[k] = img[k];
    m->image[k] = 0;
    /* Read what the manifest names, for this agent's own I/O. The KERNEL
     * parses the same bytes canonically and decides; nothing here is
     * trusted by it. */
    while (i < (bo_usize)n) {
        bo_usize s0 = i, e;
        const char *text = m->raw;
        while (i < (bo_usize)n && text[i] != '\n') i++;
        e = i++;
        if (prefix(text + s0, e - s0, "image_octets=") || prefix(text + s0, e - s0, "essais=")) {
            bo_usize at = s0; bo_u64 v = 0; int is_bytes = text[s0] == 'i';
            while (at < e && text[at] != '=') at++;
            for (at++; at < e && text[at] >= '0' && text[at] <= '9'; at++) v = v * 10 + (bo_u64)(text[at] - '0');
            if (is_bytes) m->bytes = v; else m->attempts = v;
        } else if (prefix(text + s0, e - s0, "image_sha256=") && e - s0 == 13 + 64) {
            for (k = 0; k < 32; k++) {
                int h = hexval(text[s0 + 13 + 2 * k]), l = hexval(text[s0 + 14 + 2 * k]);
                if (h < 0 || l < 0) return -1;
                m->sha256[k] = (bo_u8)(h << 4 | l);
            }
            m->has_sha = 1;
        }
    }
    return (m->bytes && m->has_sha && m->attempts) ? 1 : -1;
}

/* ---- refusals (DENY by default, each one observed) ------------------------ */

/* BOUCHAUD_UPDATED_BATTEMENT_ETAPES_V1: answer the supervisor between every
 * step that may take long under emulation (each begin verifies Ed25519 in
 * the kernel). Measured: without it, manifest parsing + the refusal suite +
 * the real begin ran ~1.4 s without serving control under TCG, against a
 * tolerance of 4 x 250 ms. A stop seen here is sticky (arret_demande). */
#define BATTEMENT() ((void)serve_control(0))

/* A signed manifest the kernel must refuse. Absent files: the check is not
 * run, and the bench, which provides them, requires the line. */
static void refus_signe(const char *texte, const char *signature, const char *signature_pq, int target, const char *quoi)
{
    static char raw[1024];
    static bo_u8 pq[BO_SIG_PQ];
    bo_u8 sig[64];
    int a_pq = 0;
    bo_i64 n, rc, fd = bo_posix_open(texte, 0);
    if (fd < 0) return;
    n = bo_posix_read(fd, raw, sizeof(raw));
    bo_posix_close(fd);
    fd = bo_posix_open(signature, 0);
    if (fd < 0) return;
    rc = bo_posix_read(fd, sig, 64);
    bo_posix_close(fd);
    if (n <= 0 || n >= (bo_i64)sizeof(raw) || rc != 64) { check(quoi, 0, n); return; }
    fd = bo_posix_open(signature_pq, 0);
    if (fd >= 0) { a_pq = bo_posix_read(fd, pq, BO_SIG_PQ) == BO_SIG_PQ; bo_posix_close(fd); }
    rc = bo_update_install_begin(cap, (bo_u32)target, raw, (bo_usize)n, sig, a_pq ? pq : 0);
    check(quoi, rc == -BO_E_ACCESS_DENIED, rc);
}

static void selftest_refusals(const struct manifest *m, int running_slot, int target)
{
    bo_i64 rc, i;
    int all_bad = 1;
    static char probe[4096];
    static char altered[1024];
    bo_u8 badsig[64];

    rc = bo_update_install_write(cap, 0, probe, sizeof(probe));
    check("write before begin is refused", rc == -BO_E_ACCESS_DENIED, rc);
    rc = bo_update_install_begin(cap, (bo_u32)running_slot, m->raw, m->raw_len, m->sig, m->a_pq ? m->sig_pq : 0);
    check("begin on the RUNNING slot is refused (I6)", rc == -BO_E_ACCESS_DENIED, rc);
    BATTEMENT();
    /* SIGNATURE TRUSTED is the kernel's call: one flipped bit of the
     * signature, or one changed byte of the manifest, and begin is refused
     * before anything is read or written. */
    for (i = 0; i < 64; i++) badsig[i] = m->sig[i];
    badsig[5] ^= 0x10;
    rc = bo_update_install_begin(cap, (bo_u32)target, m->raw, m->raw_len, badsig, m->a_pq ? m->sig_pq : 0);
    check("begin with a flipped signature bit is refused", rc == -BO_E_ACCESS_DENIED, rc);
    BATTEMENT();
    for (i = 0; i < (bo_i64)m->raw_len; i++) altered[i] = m->raw[i];
    altered[m->raw_len - 2] = altered[m->raw_len - 2] == '9' ? '8' : '9';   /* essais=N -> other N */
    rc = bo_update_install_begin(cap, (bo_u32)target, altered, m->raw_len, m->sig, m->a_pq ? m->sig_pq : 0);
    check("begin with an altered manifest (more attempts) is refused", rc == -BO_E_ACCESS_DENIED, rc);
    BATTEMENT();
    /* BOUCHAUD_POST_QUANTIQUE_V1: a key with an ML-DSA half wants both. */
    if (m->a_pq) {
        static bo_u8 badpq[BO_SIG_PQ];
        rc = bo_update_install_begin(cap, (bo_u32)target, m->raw, m->raw_len, m->sig, 0);
        check("begin without the post-quantum signature is refused", rc == -BO_E_ACCESS_DENIED, rc);
        for (i = 0; i < BO_SIG_PQ; i++) badpq[i] = m->sig_pq[i];
        badpq[1000] ^= 1;
        rc = bo_update_install_begin(cap, (bo_u32)target, m->raw, m->raw_len, m->sig, badpq);
        check("begin with a flipped post-quantum bit is refused", rc == -BO_E_ACCESS_DENIED, rc);
        BATTEMENT();
    }
    /* BOUCHAUD_ANTI_RETOUR_V1 (bench only): CORRECTLY SIGNED manifests the
     * kernel must still refuse -- an older release than the anti-rollback
     * floor, and one built for other hardware. */
    refus_signe("/update/manifest-ancien", "/update/manifest-ancien.sig", "/update/manifest-ancien.sig-pq", target,
                "begin with an OLDER signed release is refused (anti-rollback)");
    BATTEMENT();
    refus_signe("/update/manifest-materiel", "/update/manifest-materiel.sig", "/update/manifest-materiel.sig-pq", target,
                "begin with a signed release for OTHER hardware is refused");
    BATTEMENT();
    rc = bo_update_commit_health(cap);
    check("install capability cannot declare health", rc == -BO_E_ACCESS_DENIED, rc);
    rc = bo_handle_dup(cap, BO_RIGHT_INSPECT);
    check("install capability cannot be duplicated", rc < 0, rc);
    /* Another service: updated holds no handle to any other process. Every
     * handle id it does not own is unusable. */
    for (i = 1; i <= 64; i++) {
        bo_handle_t h = (bo_handle_t)i;
        if (h == control || h == cap) continue;
        rc = bo_process_kill(h);
        if (rc != -BO_E_BAD_HANDLE && rc != -BO_E_WRONG_TYPE) all_bad = 0;
    }
    check("no handle reaches another service (kill on 64 foreign ids)", all_bad, 0);
    BATTEMENT();
    /* Its whole authority: control channel, capability, its own wait set. */
    rc = bo_handle_count();
    check("handle table is exactly control + capability + waitset", rc == 3, rc);
    /* Raw disks: no path names a block device for this process. */
    rc = bo_posix_open("/dev/nvme0n1", 2);
    check("raw disk /dev/nvme0n1 not reachable", rc < 0, rc);
    rc = bo_posix_open("/dev/sda", 2);
    check("raw disk /dev/sda not reachable", rc < 0, rc);
    (void)target;
}

static bo_u8 probe_sha[32];

static void selftest_after_begin(void)
{
    static char probe[4096];
    bo_i64 rc;
    /* Past the end of the target partition: the next partition is the STATE
     * (user data) or nothing. The kernel bounds every write to the slot. */
    rc = bo_update_install_write(cap, (bo_u64)1 << 40, probe, sizeof(probe));
    check("write outside the target slot (user data) is refused", rc == -BO_E_ACCESS_DENIED, rc);
    rc = bo_update_install_write(cap, 1, probe, sizeof(probe));
    check("unaligned write is refused", rc == -BO_E_INVALID_ARGUMENT, rc);
    rc = bo_update_install_finish(cap, probe_sha, 4096, 3);
    check("finish before a full read back is refused", rc == -BO_E_ACCESS_DENIED, rc);
}

/* ---- install --------------------------------------------------------------- */

/* The image as one stream: the single file, or its parts in order. */
static bo_i64 img_fd = -1;
static int img_parties = -1;   /* -1: single file; >= 0: index of the open part */

static bo_i64 ouvre_partie(int k)
{
    char nom[40];
    bo_usize n = 0;
    const char *b = PARTIE;
    while (*b) nom[n++] = *b++;
    nom[n++] = (char)('0' + (k / 100) % 10);
    nom[n++] = (char)('0' + (k / 10) % 10);
    nom[n++] = (char)('0' + k % 10);
    nom[n] = 0;
    return bo_posix_open(nom, 0);
}

static bo_i64 image_ouvre(const char *chemin)
{
    img_fd = bo_posix_open(chemin, 0);
    img_parties = -1;
    if (img_fd < 0) {
        img_fd = ouvre_partie(0);
        if (img_fd >= 0) img_parties = 0;
    }
    return img_fd;
}

static bo_i64 image_lit(char *dst, bo_u64 want)
{
    bo_u64 lu = 0;
    while (lu < want) {
        bo_i64 got = bo_posix_read(img_fd, dst + lu, want - lu);
        if (got < 0) return got;
        if (got == 0) {
            if (img_parties < 0) break;
            bo_posix_close(img_fd);
            img_fd = ouvre_partie(++img_parties);
            if (img_fd < 0) break;          /* no more parts */
            continue;
        }
        lu += (bo_u64)got;
    }
    return (bo_i64)lu;
}

static void image_ferme(void) { if (img_fd >= 0) bo_posix_close(img_fd); img_fd = -1; }

static int echec_voulu_ota;   /* bench: corrupt the digest at THIS finish */

static int install(const struct manifest *m, int target)
{
    bo_u64 off = 0;
    bo_i64 fd, rc;
    struct bo_line l;

    if (arret_demande) return 0;
    rc = bo_update_install_begin(cap, (bo_u32)target, m->raw, m->raw_len, m->sig, m->a_pq ? m->sig_pq : 0);
    check("begin on the inactive slot: signed manifest trusted by the kernel", rc == 0, rc);
    BATTEMENT();
    if (rc != 0) return 0;
    if (m->selftest) { selftest_after_begin(); BATTEMENT(); }
    fd = image_ouvre(m->image);
    check("image readable", fd >= 0, fd);
    if (fd < 0) return 0;
    while (off < m->bytes) {
        bo_u64 want = m->bytes - off < CHUNK ? m->bytes - off : CHUNK;
        if (!serve_control(0)) { image_ferme(); return 0; }   /* before the read, too */
        bo_u64 t0 = (bo_u64)bo_time_now_ns();
        bo_i64 got = image_lit(chunk, want), pad;
        note(m_lecture, &n_lecture, (bo_u64)bo_time_now_ns() - t0);
        if (got <= 0) { check("image shorter than its manifest", 0, (bo_i64)off); image_ferme(); return 0; }
        /* Block-aligned writes: the tail is zero-padded; the hash covers
         * exactly `bytes`. */
        for (pad = got; pad % 4096; pad++) chunk[pad] = 0;
        t0 = (bo_u64)bo_time_now_ns();
        rc = bo_update_install_write(cap, off, chunk, (bo_u64)pad);
        note(m_ecriture, &n_ecriture, (bo_u64)bo_time_now_ns() - t0);
        if (rc != 0) { check("write into the inactive slot", 0, rc); image_ferme(); return 0; }
        off += (bo_u64)got;
        if (mort_voulue && morts == 0 && off >= (1u << 20)) meurt_volontairement("write");
        if (off % (16u << 20) < (bo_u64)got) {
            struct bo_line l;
            bo_line_begin(&l);
            bo_line_str(&l, "UPDATED_PROGRESS");
            bo_line_kv(&l, "written", (bo_i64)off);
            bo_line_kv(&l, "t_ms", bo_time_now_ns() / 1000000);
            bo_line_end(&l);
        }
        if (!serve_control(0)) { image_ferme(); return 0; }
    }
    image_ferme();
    /* Read back from the DISK, chunk by chunk, still answering heartbeats. */
    do {
        bo_u64 t0 = (bo_u64)bo_time_now_ns();
        rc = bo_update_install_verify(cap, m->bytes);
        note(m_verif, &n_verif, (bo_u64)bo_time_now_ns() - t0);
        if (mort_voulue && morts == 1 && rc > 0 && rc < (bo_i64)m->bytes - (4 << 20)) meurt_volontairement("verify");
        if (!serve_control(0)) return 0;
    } while (rc > 0);
    publie("lecture_image", m_lecture, n_lecture);
    publie("ecriture_slot", m_ecriture, n_ecriture);
    publie("relecture_disque", m_verif, n_verif);
    {
        struct bo_line l;
        bo_line_begin(&l);
        bo_line_str(&l, "UPDATED_MESURE etape=battement");
        bo_line_kv(&l, "ecart_service_max_us", (bo_i64)(ecart_service_max / 1000));
        bo_line_end(&l);
    }
    check("read back from the disk", rc == 0, rc);
    if (rc != 0) return 0;
    if (m->selftest) {
        /* HASH VALID is decided on what the disk returned: one flipped bit
         * in the expected digest and the kernel refuses the candidate. */
        bo_u8 faux[32];
        int k;
        for (k = 0; k < 32; k++) faux[k] = m->sha256[k];
        faux[31] ^= 1;
        rc = bo_update_install_finish(cap, faux, m->bytes, (bo_u32)m->attempts);
        check("a digest other than the signed one is refused", rc == -BO_E_ACCESS_DENIED, rc);
    }
    if (echec_voulu_ota) {
        bo_u8 faux[32];
        int k;
        for (k = 0; k < 32; k++) faux[k] = m->sha256[k];
        faux[0] ^= 0x80;
        echec_voulu_ota = 0;
        bo_say("UPDATED_OTA_ECHEC_VOLONTAIRE etape=finish\n");
        rc = bo_update_install_finish(cap, faux, m->bytes, (bo_u32)m->attempts);
        bo_line_begin(&l);
        bo_line_str(&l, rc == 0 ? "UPDATED_INSTALL_OK" : "UPDATED_INSTALL_FAIL");
        bo_line_kv(&l, "target", target);
        bo_line_str(&l, " temoin=echec_voulu");
        bo_line_end(&l);
        return rc == 0;
    }
    rc = bo_update_install_finish(cap, m->sha256, m->bytes, (bo_u32)m->attempts);
    check("finish: read back, SHA-256 matches, candidate declared", rc == 0, rc);
    bo_line_begin(&l);
    bo_line_str(&l, rc == 0 ? "UPDATED_INSTALL_OK" : "UPDATED_INSTALL_FAIL");
    bo_line_kv(&l, "target", target);
    bo_line_kv(&l, "bytes", (bo_i64)m->bytes);
    bo_line_kv(&l, "attempts", (bo_i64)m->attempts);
    bo_line_str(&l, rc == 0 ? " signature=trusted hash=valid" : " signature=? hash=?");
    bo_line_end(&l);
    return rc == 0;
}

int bo_main(const struct bo_start *start)
{
    struct bo_handle_info info;
    struct bo_update_state st;
    struct manifest m;
    bo_i64 w, rc;
    int i;

    if (start->bootstrap_count != 2) { bo_say("[UPDATED] FAIL bootstrap_count\n"); return 2; }
    control = start->bootstrap[0];
    cap = start->bootstrap[1];
    if (bo_handle_info(cap, &info) != 0 || info.kind != BO_KIND_UPDATE) {
        bo_say("[UPDATED] FAIL no_update_capability\n");
        return 2;
    }
    w = bo_waitset_create();
    if (w < 0 || bo_waitset_add((bo_handle_t)w, control, KEY_CONTROL) != 0) return 3;
    ws = (bo_handle_t)w;
    /* Answer hello first: the supervisor starts its clock at spawn. */
    for (i = 0; i < 50; i++) serve_control(10000000UL);

    for (i = 0; i < 32; i++) m.image[i] = 0;
    m.bytes = m.attempts = 0; m.selftest = m.has_sha = 0;
    rc = parse_manifest(&m);
    BATTEMENT();
    {
        struct bo_line l;
        bo_line_begin(&l);
        bo_line_str(&l, "UPDATED_BEGIN");
        bo_line_kv(&l, "rights", (bo_i64)info.rights);
        bo_line_kv(&l, "manifest", rc);
        bo_line_end(&l);
    }
    if (rc == 1 && bo_update_state(cap, &st) == 0) {
        int running = (int)st.booted_slot, target = 1 - running;
        if (m.selftest) {
            bo_i64 fdm = bo_posix_open(SELFTEST_MORT, 0);
            if (fdm >= 0) { mort_voulue = 1; bo_posix_close(fdm); }
            morts = lit_morts();
        }
        if (mort_voulue && morts > 0) {
            /* A successor: it must inherit no authority from the dead owner,
             * and the dead owner must not have produced a Candidate. */
            static char probe[4096];
            bo_i64 w = bo_update_install_write(cap, 0, probe, sizeof(probe));
            check("successor: the dead owner's session is not usable", w == -BO_E_ACCESS_DENIED, w);
            check("successor: no premature Candidate in META", st.state_b == 0 && st.state_a == 2, (bo_i64)st.state_b);
            if (morts >= 2) bo_say("UPDATED_SUCCESSEUR_APRES_DEUX_MORTS\n");
        }
        if (m.selftest) { selftest_refusals(&m, running, target); BATTEMENT(); }
        if (st.state_a == 1 || st.state_b == 1) {
            bo_say("UPDATED_SKIP candidate_already_pending\n");
        } else if (st.active_slot != st.booted_slot) {
            bo_say("UPDATED_SKIP not_running_the_active_slot\n");
        } else {
            install(&m, target);
        }
        if (m.selftest) {
            struct bo_line l;
            bo_line_begin(&l);
            bo_line_str(&l, failures ? "UPDATED_REFUSALS_FAIL" : "UPDATED_REFUSALS_OK");
            bo_line_kv(&l, "failures", failures);
            bo_line_end(&l);
        }
    } else if (rc == 0) {
        bo_say("UPDATED_IDLE no_pending_update\n");
        /* BOUCHAUD_OTA_V1: a release may be STAGED later by the OTA agent,
         * which writes PRET last. Same checks as at boot; the kernel
         * re-verifies everything (signature, hardware, floor, digest). */
        /* Revue #308: NEVER stop watching -- a failed install must not
         * leave the machine unable to take the next offer. Each generation
         * written by the agent ("pret generation=N") is handled ONCE;
         * "en_cours" (parts being written) is never handled. */
        {
            static char vu[64], lu[64];
            int temoin = 0;
            bo_i64 ft = bo_posix_open(TEMOIN_ECHEC_OTA, 0);
            if (ft >= 0) { temoin = 1; bo_posix_close(ft); }
            vu[0] = 0;
            for (;;) {
                bo_i64 fp, n;
                int k, pareil;
                if (!serve_control(1000000000UL)) return 0;
                fp = bo_posix_open(PRET, 0);
                if (fp < 0) continue;
                n = bo_posix_read(fp, lu, sizeof(lu) - 1);
                bo_posix_close(fp);
                if (n <= 0) continue;
                lu[n] = 0;
                if (!prefix(lu, (bo_usize)n, "pret ")) continue;
                pareil = 1;
                for (k = 0; k <= n; k++) if (lu[k] != vu[k]) { pareil = 0; break; }
                if (pareil) continue;
                for (k = 0; k <= n; k++) vu[k] = lu[k];
                rc = parse_manifest(&m);
                /* `lu` is "pret generation=N\n": each generation is named. */
                bo_say(rc == 1 ? "UPDATED_OTA_RELEASE_STAGED " : "UPDATED_OTA_STAGED_INVALID ");
                bo_say(lu);
                if (rc == 1 && bo_update_state(cap, &st) == 0) {
                    int running = (int)st.booted_slot;
                    if (st.state_a == 1 || st.state_b == 1) bo_say("UPDATED_SKIP candidate_already_pending\n");
                    else if (st.active_slot != st.booted_slot) bo_say("UPDATED_SKIP not_running_the_active_slot\n");
                    else {
                        if (temoin) { echec_voulu_ota = 1; temoin = 0; }
                        install(&m, 1 - running);
                    }
                }
            }
        }
    } else {
        bo_say("UPDATED_IDLE manifest_invalid\n");
    }
    for (;;) if (!serve_control(1000000000UL)) return 0;
}
