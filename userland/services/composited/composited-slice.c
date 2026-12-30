/*
 * `composited` -- le premier tranchant vertical du compositeur ring 3.
 *
 * CE QUE CE PROGRAMME PROUVE
 * ==========================
 *
 * Que le chemin complet d'une trame passe par l'ABI NATIVE de Bouchaud, en
 * ring 3, sans une seule primitive Linux :
 *
 *   1. le compositeur cree la region partagee (deux tampons) et un canal ;
 *   2. le client demande une surface ;
 *   3. le compositeur la lui accorde, et lui transfere la region en
 *      LECTURE-ECRITURE ATTENUEE -- pas de DUP, pas de TRANSFER : le client ne
 *      peut ni multiplier ni repasser la capacite ;
 *   4. le client dessine dans le tampon qu'il POSSEDE ;
 *   5. il annonce `TrameLivree { tampon, degat }` et signale l'evenement ;
 *   6. le compositeur attend sur un waitset, compose, presente ;
 *   7. il RENVOIE le tampon libere -- le pas qu'on oublie, et celui dont
 *      l'absence dechire l'affichage.
 *
 * CE QU'IL NE PROUVE PAS
 * ======================
 *
 * Les deux roles vivent dans le meme processus, relies par un vrai canal
 * natif. L'isolation par processus viendra avec le lancement de service ; ce
 * qui est deja reel ici, c'est le PROTOCOLE, les objets noyau, l'attenuation
 * des droits et la propriete des tampons. Ce sont eux qui decident si un
 * compositeur ring 3 est possible ; le decoupage en processus est ensuite une
 * question de lancement, pas de contrat.
 *
 * Aucune libc n'est liee. Les seuls appels Linux sont `write` sur la sortie
 * serie et `exit_group`, pour rendre un verdict.
 */

typedef unsigned long u64;
typedef unsigned int u32;
typedef long i64;

#include "protocole.h"
#include "police5x7.h"

#define BO_BASE           0x424f0000UL
#define BO_HANDLE_CLOSE   (BO_BASE + 0x01)
#define BO_HANDLE_DUP     (BO_BASE + 0x02)
#define BO_HANDLE_INFO    (BO_BASE + 0x03)
#define BO_CHANNEL_CREATE (BO_BASE + 0x10)
#define BO_CHANNEL_SEND   (BO_BASE + 0x11)
#define BO_CHANNEL_RECV   (BO_BASE + 0x12)
#define BO_CHANNEL_SEND_ATTENUE (BO_BASE + 0x13)
#define BO_EVENT_CREATE   (BO_BASE + 0x20)
#define BO_EVENT_SIGNAL   (BO_BASE + 0x21)
#define BO_EVENT_RESET    (BO_BASE + 0x22)
#define BO_WAITSET_CREATE (BO_BASE + 0x30)
#define BO_WAITSET_ADD    (BO_BASE + 0x31)
#define BO_WAITSET_POLL   (BO_BASE + 0x33)
#define BO_SHM_CREATE     (BO_BASE + 0x40)
#define BO_SHM_SIZE       (BO_BASE + 0x41)
#define BO_SHM_READ       (BO_BASE + 0x42)
#define BO_SHM_WRITE      (BO_BASE + 0x43)
#define BO_SHM_FILL_RECT  (BO_BASE + 0x44)
#define BO_SHM_MAP        (BO_BASE + 0x45)
#define BO_DISPLAY_PRESENT (BO_BASE + 0x80)
#define BO_DISPLAY_INFO    (BO_BASE + 0x81)
#define BO_FENETRE_POMPE   (BO_BASE + 0x90)
#define BO_FENETRE_LIT     (BO_BASE + 0x91)
#define BO_FENETRE_CONFIGURE (BO_BASE + 0x92)
#define BO_FENETRE_FERME   (BO_BASE + 0x93)
#define BO_DISPLAY_RELANCE_CLIENT (BO_BASE + 0x82)
#define BO_DISPLAY_ENTREES (BO_BASE + 0x83)
#define BO_FENETRE_ENTREE  (BO_BASE + 0x94)
#define BO_WAITSET_REMOVE  (BO_BASE + 0x32)
#define BO_WAITSET_WAIT    (BO_BASE + 0x34)
#define BO_TIME_NOW        (BO_BASE + 0x60)

#define BO_RIGHT_READ     (1u << 0)
#define BO_RIGHT_WRITE    (1u << 1)
#define BO_RIGHT_MAP      (1u << 3)
#define BO_RIGHT_DUP      (1u << 4)
#define BO_RIGHT_TRANSFER (1u << 5)
#define BO_RIGHT_INSPECT  (1u << 6)
#define BO_E_INVALID_ARGUMENT 2
#define BO_E_ACCESS_DENIED    5
#define BO_E_FAULT           11
#define BO_E_TIMED_OUT       14
#define BO_SIGNAL_READABLE    (1u << 0)
#define BO_SIGNAL_PEER_CLOSED (1u << 3)

#define BO_SIGNAL_SIGNALED (1u << 2)

struct bo_recv_meta { u64 bytes; u64 handles; };
struct bo_handle_info { u32 kind; u32 rights; u32 signals; u32 reserved; };
struct bo_wait_event { u64 key; u32 signals; u32 reserved; };

static inline i64 sys6(u64 nr, u64 a, u64 b, u64 c, u64 d, u64 e, u64 f)
{
    register u64 r10 __asm__("r10") = d;
    register u64 r8  __asm__("r8")  = e;
    register u64 r9  __asm__("r9")  = f;
    i64 ret;
    __asm__ volatile("syscall"
        : "=a"(ret)
        : "a"(nr), "D"(a), "S"(b), "d"(c), "r"(r10), "r"(r8), "r"(r9)
        : "rcx", "r11", "memory");
    return ret;
}

static void ecris(const char *texte)
{
    unsigned long n = 0;
    while (texte[n]) n++;
    sys6(1, 1, (u64)texte, n, 0, 0, 0);
}

/* Une ligne = UNE ecriture : le compositeur lance par le noyau ecrit sur la
 * meme console que les sondes de l'autorun, en meme temps qu'elles. */
static char ligne_sortie[192];

static void ecris_ligne(const char *a, const char *b)
{
    unsigned long n = 0;
    for (; *a && n < sizeof(ligne_sortie) - 2; a++) ligne_sortie[n++] = *a;
    for (; *b && n < sizeof(ligne_sortie) - 2; b++) ligne_sortie[n++] = *b;
    ligne_sortie[n++] = '\n';
    ligne_sortie[n] = 0;
    ecris(ligne_sortie);
}

static void ecris_nombre(const char *etiquette, i64 valeur)
{
    char tampon[32];
    int i = 30;
    int negatif = valeur < 0;
    u64 reste = negatif ? (u64)(-valeur) : (u64)valeur;
    tampon[31] = 0;
    if (reste == 0) tampon[i--] = '0';
    while (reste) { tampon[i--] = (char)('0' + (reste % 10)); reste /= 10; }
    if (negatif) tampon[i--] = '-';
    ecris_ligne(etiquette, &tampon[i + 1]);
}

static int echecs = 0;

static void exige(int condition, const char *nom)
{
    if (!condition) echecs++;
    ecris_ligne(condition ? "[COMPOSITED] ok   " : "[COMPOSITED] ECHEC ", nom);
}

/* --- Geometrie du tranchant ------------------------------------------------ */

#define LARGEUR   64u
#define HAUTEUR   32u
#define PAS       (LARGEUR * 4u)
#define OCTETS_TAMPON (PAS * HAUTEUR)
#define OCTETS_REGION (OCTETS_TAMPON * COMPOSITED_TAMPONS)

/* Le compositeur, reduit a ce qui decide : la propriete des tampons. */
enum proprietaire { PROP_CLIENT = 0, PROP_COMPOSITEUR = 1, PROP_AFFICHE = 2 };

struct surface {
    u32 id;
    u32 largeur, hauteur, pas;
    enum proprietaire proprietaires[COMPOSITED_TAMPONS];
    int affiche;              /* -1 si aucun */
    u32 degat_x, degat_y, degat_w, degat_h;
    u32 derniere_trame;
};

static u32 pixels_composes = 0;
static u32 trames_presentees = 0;

/* Rogne un degat a la surface : un client peut se tromper, ou mentir. */
static void accumule_degat(struct surface *s, u32 x, u32 y, u32 w, u32 h)
{
    if (x >= s->largeur || y >= s->hauteur || w == 0 || h == 0) return;
    if (x + w > s->largeur) w = s->largeur - x;
    if (y + h > s->hauteur) h = s->hauteur - y;
    if (s->degat_w == 0 || s->degat_h == 0) {
        s->degat_x = x; s->degat_y = y; s->degat_w = w; s->degat_h = h;
        return;
    }
    u32 x0 = s->degat_x < x ? s->degat_x : x;
    u32 y0 = s->degat_y < y ? s->degat_y : y;
    u32 x1 = (s->degat_x + s->degat_w) > (x + w) ? (s->degat_x + s->degat_w) : (x + w);
    u32 y1 = (s->degat_y + s->degat_h) > (y + h) ? (s->degat_y + s->degat_h) : (y + h);
    s->degat_x = x0; s->degat_y = y0; s->degat_w = x1 - x0; s->degat_h = y1 - y0;
}


/* --- BOUCHAUD_COMPOSITORD_PRESENTATION_V1 : poser une surface a l'ecran ----
 *
 * Lance par le NOYAU sous le nom `/bin/composited` (seule origine de la
 * capacite d'affichage), le service recoit `BO_DISPLAY=<handle>` dans son
 * environnement. Il remplit une surface 320x200 avec une MIRE (chaque pixel
 * encode sa position, la meme que `tools/userland/mire-gpu.c`), la fait
 * poser en (100,100) par `bo_display_present`, et compare l'empreinte des
 * pixels RELUS a l'ecran par le noyau avec la sienne. Le banc capture ensuite
 * l'ecran de QEMU et decode la mire au pixel.
 *
 * Sans capacite (lance par l'autorun), seul le refus est verifie.
 */

#define MIRE_L 320u
#define MIRE_H 200u
#define MIRE_X 100u
#define MIRE_Y 100u

static u32 pixel_mire(u32 x, u32 y)
{
    u32 r = y & 0xffu, g = x & 0xffu, b = 0x80u | ((y >> 8) << 3) | (x >> 8);
    return (r << 16) | (g << 8) | b;
}

/* FNV-1a 64 bits sur les trois octets RVB, tronquee a 62 bits : la meme que
 * `affichage_contrat::empreinte` (test hote `test_affichage_contrat.rs`). */
static u64 empreinte_fnv(u32 l, u32 h)
{
    u64 e = 0xcbf29ce484222325UL;
    for (u32 y = 0; y < h; y++)
        for (u32 x = 0; x < l; x++) {
            u32 v = pixel_mire(x, y) & 0xffffffu;
            for (u32 k = 0; k < 4; k++) {
                e ^= (v >> (8 * k)) & 0xffu;
                e *= 0x100000001b3UL;
            }
        }
    return e & 0x3fffffffffffffffUL;
}

struct demande_presentation {
    u32 largeur, hauteur, x, y, l, h, dest_x, dest_y;
};

static i64 presente(i64 affichage, i64 region, u32 x, u32 y, u32 l, u32 h, u32 dx, u32 dy)
{
    struct demande_presentation d = { MIRE_L, MIRE_H, x, y, l, h, dx, dy };
    return sys6(BO_DISPLAY_PRESENT, (u64)affichage, (u64)region, (u64)&d, 0, 0, 0);
}

static u32 ligne_mire[MIRE_L];

static i64 region_mire(void)
{
    i64 region = sys6(BO_SHM_CREATE, MIRE_L * MIRE_H * 4u, 0, 0, 0, 0, 0);
    if (region < 0) return region;
    for (u32 y = 0; y < MIRE_H; y++) {
        for (u32 x = 0; x < MIRE_L; x++) ligne_mire[x] = pixel_mire(x, y);
        if (sys6(BO_SHM_WRITE, (u64)region, (u64)y * MIRE_L * 4u, (u64)ligne_mire, MIRE_L * 4u, 0, 0) < 0)
            return -1;
    }
    return region;
}

static int presentation(i64 affichage)
{
    i64 region = region_mire();
    exige(region > 0, "presentation : region de la mire creee et remplie");
    if (region <= 0) return 1;

    if (affichage < 0) {
        /* Sans capacite : une region n'est pas une capacite d'affichage. */
        i64 r = presente(region, region, 0, 0, MIRE_L, MIRE_H, MIRE_X, MIRE_Y);
        ecris_nombre("[COMPOSITED] present_sans_capacite=", r);
        exige(r == -BO_E_ACCESS_DENIED, "presentation refusee sans capacite affichage");
        sys6(BO_HANDLE_CLOSE, (u64)region, 0, 0, 0, 0, 0);
        return 0;
    }

    /* Refus AVEC la capacite : bornes et droits. */
    i64 r = presente(affichage, region, 1, 0, MIRE_L, MIRE_H, MIRE_X, MIRE_Y);
    exige(r == -BO_E_INVALID_ARGUMENT, "rectangle hors de la surface refuse");
    r = presente(affichage, region, 0, 0, MIRE_L, MIRE_H, 0xfffffff0u, MIRE_Y);
    exige(r == -BO_E_INVALID_ARGUMENT, "destination hors ecran (debordement u32) refusee");
    i64 ecriture_seule = sys6(BO_HANDLE_DUP, (u64)region, BO_RIGHT_WRITE, 0, 0, 0, 0);
    exige(ecriture_seule > 0, "region dupliquee en ecriture seule");
    r = presente(affichage, ecriture_seule, 0, 0, MIRE_L, MIRE_H, MIRE_X, MIRE_Y);
    exige(r == -BO_E_ACCESS_DENIED, "region sans droit de lecture refusee");
    r = presente(affichage, affichage, 0, 0, MIRE_L, MIRE_H, MIRE_X, MIRE_Y);
    exige(r == -BO_E_ACCESS_DENIED, "la capacite ne sert pas de region");
    i64 copie = sys6(BO_HANDLE_DUP, (u64)affichage, BO_RIGHT_INSPECT, 0, 0, 0, 0);
    exige(copie < 0, "la capacite affichage ne se duplique pas");

    /* La presentation reelle, verifiee par relecture. */
    u64 attendue = empreinte_fnv(MIRE_L, MIRE_H);
    r = presente(affichage, region, 0, 0, MIRE_L, MIRE_H, MIRE_X, MIRE_Y);
    ecris_nombre("[COMPOSITED] empreinte_attendue=", (i64)attendue);
    ecris_nombre("[COMPOSITED] empreinte_relue=", r);
    exige(r >= 0 && (u64)r == attendue, "mire posee sur ecran, relue au pixel par le noyau");

    sys6(BO_HANDLE_CLOSE, (u64)ecriture_seule, 0, 0, 0, 0, 0);
    sys6(BO_HANDLE_CLOSE, (u64)region, 0, 0, 0, 0, 0);
    if (echecs == 0) {
        ecris("COMPOSITED_PRESENTATION_OK rect=320x200@100,100\n");
        /* La mire reste seule a l'ecran le temps que le banc la photographie :
         * la console qui defile ensuite la recouvrait parfois avant. */
        for (i64 t = sys6(BO_TIME_NOW, 0, 0, 0, 0, 0, 0); sys6(BO_TIME_NOW, 0, 0, 0, 0, 0, 0) - t < 2000000000;) { }
        return 0;
    }
    ecris("COMPOSITED_PRESENTATION_FAIL\n");
    return 1;
}

/* `NOM=<n>` (decimal) dans l'environnement, -1 sinon. */
static i64 variable_nombre(u64 *pile, const char *nom)
{
    u64 argc = pile[0];
    char **envp = (char **)(pile + 1 + argc + 1);
    for (; *envp; envp++) {
        const char *e = *envp, *c = nom;
        while (*c && *e == *c) { e++; c++; }
        if (*c) continue;
        i64 v = 0;
        if (!*e) return -1;
        while (*e >= '0' && *e <= '9') v = v * 10 + (*e++ - '0');
        return *e ? -1 : v;
    }
    return -1;
}

/* `BO_DISPLAY=<n>` dans l'environnement, -1 sinon. */
static i64 capacite_affichage(u64 *pile)
{
    return variable_nombre(pile, "BO_DISPLAY=");
}

int principal(void)
{
    ecris("[COMPOSITED] tranchant vertical ring3 sur ABI native\n");

    /* --- 1. Le compositeur cree ses objets --------------------------------- */
    i64 region = sys6(BO_SHM_CREATE, OCTETS_REGION, 0, 0, 0, 0, 0);
    exige(region > 0, "region partagee creee");
    exige(sys6(BO_SHM_SIZE, (u64)region, 0, 0, 0, 0, 0) == (i64)OCTETS_REGION,
          "taille de la region conforme");

    u64 paire[2] = {0, 0};
    exige(sys6(BO_CHANNEL_CREATE, (u64)paire, 0, 0, 0, 0, 0) == 0, "canal cree");
    i64 cote_compositeur = (i64)paire[0];
    i64 cote_client = (i64)paire[1];
    exige(cote_compositeur > 0 && cote_client > 0, "deux extremites valides");

    i64 trame_prete = sys6(BO_EVENT_CREATE, 0, 0, 0, 0, 0, 0);
    exige(trame_prete > 0, "evenement de trame cree");

    i64 attente = sys6(BO_WAITSET_CREATE, 0, 0, 0, 0, 0, 0);
    exige(attente > 0, "waitset cree");
    exige(sys6(BO_WAITSET_ADD, (u64)attente, (u64)trame_prete, 7, 0, 0, 0) == 0,
          "evenement inscrit dans le waitset");

    /* --- 2. Le client demande une surface ---------------------------------- */
    unsigned char message[COMPOSITED_ENTETE + 64];
    co_pose_entete(message, COMPOSITED_DEMANDE_SURFACE, 8, 1);
    co_pose_u32(message + COMPOSITED_ENTETE, 0, LARGEUR);
    co_pose_u32(message + COMPOSITED_ENTETE, 4, HAUTEUR);
    exige(sys6(BO_CHANNEL_SEND, (u64)cote_client, (u64)message,
               COMPOSITED_ENTETE + 8, 0, 0, 0) >= 0,
          "demande de surface envoyee");

    unsigned char recu[COMPOSITED_ENTETE + 64];
    struct bo_recv_meta meta = {0, 0};
    i64 lu = sys6(BO_CHANNEL_RECV, (u64)cote_compositeur, (u64)recu, sizeof(recu),
                  0, 0, (u64)&meta);
    exige(lu > 0 && co_entete_valide(recu), "le compositeur recoit un message valide");
    exige(co_genre(recu) == COMPOSITED_DEMANDE_SURFACE, "et c'est bien la demande");

    /* --- 3. Le compositeur accorde, et ATTENUE les droits ------------------ */
    struct surface surface;
    surface.id = 1;
    surface.largeur = co_lit_u32(recu, COMPOSITED_ENTETE + 0);
    surface.hauteur = co_lit_u32(recu, COMPOSITED_ENTETE + 4);
    surface.pas = surface.largeur * 4;
    surface.proprietaires[0] = PROP_CLIENT;
    surface.proprietaires[1] = PROP_COMPOSITEUR;
    surface.affiche = -1;
    surface.degat_x = surface.degat_y = surface.degat_w = surface.degat_h = 0;
    surface.derniere_trame = 0;
    exige(surface.largeur == LARGEUR && surface.hauteur == HAUTEUR,
          "geometrie demandee transmise fidelement");

    /*
     * L'attenuation est le point du chantier 7 dont ce service depend : le
     * compositeur POSSEDE la region en lecture-ecriture, et n'en donne au
     * client qu'une capacite sans DUP ni TRANSFER. Le client peut dessiner ;
     * il ne peut ni multiplier la capacite ni la repasser plus loin.
     */
    u64 handles[1] = { (u64)region };
    u32 masques[1] = { BO_RIGHT_READ | BO_RIGHT_WRITE | BO_RIGHT_MAP | BO_RIGHT_INSPECT };
    unsigned char accordee[COMPOSITED_ENTETE + COMPOSITED_TAILLE_SURFACE_ACCORDEE];
    co_pose_entete(accordee, COMPOSITED_SURFACE_ACCORDEE,
                   COMPOSITED_TAILLE_SURFACE_ACCORDEE, 2);
    unsigned char *charge = accordee + COMPOSITED_ENTETE;
    co_pose_u32(charge, 0, surface.id);
    co_pose_u32(charge, 4, surface.largeur);
    co_pose_u32(charge, 8, surface.hauteur);
    co_pose_u32(charge, 12, surface.pas);
    co_pose_u32(charge, 16, COMPOSITED_ECHELLE_UNITE);
    co_pose_u32(charge, 20, COMPOSITED_TAMPONS);
    co_pose_u32(charge, 24, 0);
    co_pose_u32(charge, 28, 0); /* tampon initial */

    i64 envoye = sys6(BO_CHANNEL_SEND_ATTENUE, (u64)cote_compositeur, (u64)accordee,
                      sizeof(accordee), (u64)handles, 1, (u64)masques);
    exige(envoye >= 0, "surface accordee, region transferee attenuee");

    struct bo_recv_meta meta_client = {0, 0};
    u64 recus[1] = {0};
    unsigned char rep[COMPOSITED_ENTETE + COMPOSITED_TAILLE_SURFACE_ACCORDEE];
    lu = sys6(BO_CHANNEL_RECV, (u64)cote_client, (u64)rep, sizeof(rep),
              (u64)recus, 1, (u64)&meta_client);
    exige(lu > 0 && co_genre(rep) == COMPOSITED_SURFACE_ACCORDEE,
          "le client recoit sa surface");
    exige(meta_client.handles == 1, "et la capacite qui va avec");

    struct bo_handle_info info = {0, 0, 0, 0};
    exige(sys6(BO_HANDLE_INFO, recus[0], (u64)&info, 0, 0, 0, 0) == 0,
          "la capacite recue est inspectable");
    exige((info.rights & BO_RIGHT_WRITE) != 0, "le client peut dessiner");
    exige((info.rights & BO_RIGHT_DUP) == 0,
          "le client NE PEUT PAS multiplier la capacite");
    exige((info.rights & BO_RIGHT_TRANSFER) == 0,
          "ni la repasser a un tiers");
    exige(sys6(BO_HANDLE_DUP, recus[0], BO_RIGHT_READ, 0, 0, 0, 0) < 0,
          "et la duplication est effectivement refusee");

    /* --- 4. Le client dessine dans le tampon qu'il possede ------------------ */
    u32 tampon_client = co_lit_u32(rep, COMPOSITED_ENTETE + 28);
    exige(tampon_client == 0, "le client possede le tampon initial");
    u32 decalage = tampon_client * OCTETS_TAMPON;

    unsigned char ligne[PAS];
    for (unsigned i = 0; i < PAS; i += 4) {
        ligne[i + 0] = 0x20; ligne[i + 1] = 0x40;
        ligne[i + 2] = 0x80; ligne[i + 3] = 0xFF;
    }
    i64 ecrit = sys6(BO_SHM_WRITE, recus[0], decalage, (u64)ligne, PAS, 0, 0);
    exige(ecrit == (i64)PAS, "le client ecrit une ligne dans son tampon");

    /* --- 5. Trame livree, evenement signale -------------------------------- */
    unsigned char livree[COMPOSITED_ENTETE + COMPOSITED_TAILLE_TRAME_LIVREE];
    co_pose_entete(livree, COMPOSITED_TRAME_LIVREE,
                   COMPOSITED_TAILLE_TRAME_LIVREE, 3);
    charge = livree + COMPOSITED_ENTETE;
    co_pose_u32(charge, 0, surface.id);
    co_pose_u32(charge, 4, tampon_client);
    co_pose_u32(charge, 8, 1);          /* numero de trame */
    co_pose_u32(charge, 12, 0);         /* degat.x */
    co_pose_u32(charge, 16, 0);         /* degat.y */
    co_pose_u32(charge, 20, LARGEUR);   /* degat.largeur */
    co_pose_u32(charge, 24, 1);         /* degat.hauteur */
    exige(sys6(BO_CHANNEL_SEND, (u64)cote_client, (u64)livree, sizeof(livree),
               0, 0, 0) >= 0, "trame livree envoyee");
    exige(sys6(BO_EVENT_SIGNAL, (u64)trame_prete, 0, 0, 0, 0, 0) == 0,
          "evenement de trame signale");

    /* --- 6. Le compositeur attend, compose, presente ------------------------ */
    struct bo_wait_event evenements[4];
    i64 prets = sys6(BO_WAITSET_POLL, (u64)attente, (u64)evenements, 4, 0, 0, 0);
    exige(prets == 1, "le waitset reveille le compositeur");
    exige(evenements[0].key == 7, "et nomme la source du reveil");
    exige((evenements[0].signals & BO_SIGNAL_SIGNALED) != 0, "l'evenement est arme");

    unsigned char trame[COMPOSITED_ENTETE + COMPOSITED_TAILLE_TRAME_LIVREE];
    lu = sys6(BO_CHANNEL_RECV, (u64)cote_compositeur, (u64)trame, sizeof(trame),
              0, 0, (u64)&meta);
    exige(lu > 0 && co_genre(trame) == COMPOSITED_TRAME_LIVREE,
          "le compositeur recoit la trame");

    charge = trame + COMPOSITED_ENTETE;
    u32 tampon = co_lit_u32(charge, 4);
    exige(tampon < COMPOSITED_TAMPONS
          && surface.proprietaires[tampon] == PROP_CLIENT,
          "le tampon livre appartenait bien au client");
    surface.proprietaires[tampon] = PROP_COMPOSITEUR;
    surface.derniere_trame = co_lit_u32(charge, 8);
    accumule_degat(&surface, co_lit_u32(charge, 12), co_lit_u32(charge, 16),
                   co_lit_u32(charge, 20), co_lit_u32(charge, 24));
    exige(surface.degat_w == LARGEUR && surface.degat_h == 1,
          "le degat est accumule, rogne a la surface");

    /* Le compositeur LIT les pixels du tampon livre : c'est la composition. */
    unsigned char relu[PAS];
    i64 pris = sys6(BO_SHM_READ, (u64)region, tampon * OCTETS_TAMPON,
                    (u64)relu, PAS, 0, 0);
    exige(pris == (i64)PAS, "le compositeur relit le tampon livre");
    int identique = 1;
    for (unsigned i = 0; i < PAS; i++) if (relu[i] != ligne[i]) identique = 0;
    exige(identique,
          "les pixels ecrits par le client sont ceux que le compositeur compose");
    pixels_composes += surface.degat_w * surface.degat_h;
    trames_presentees++;

    /* --- 7. Le tampon libere revient au client ----------------------------- */
    int ancien = surface.affiche;
    surface.proprietaires[tampon] = PROP_AFFICHE;
    surface.affiche = (int)tampon;
    u32 rendu = 0;
    int a_rendu = 0;
    if (ancien >= 0 && (u32)ancien != tampon) {
        surface.proprietaires[ancien] = PROP_CLIENT;
        rendu = (u32)ancien; a_rendu = 1;
    } else {
        for (u32 autre = 0; autre < COMPOSITED_TAMPONS; autre++) {
            if (autre != tampon && surface.proprietaires[autre] == PROP_COMPOSITEUR) {
                surface.proprietaires[autre] = PROP_CLIENT;
                rendu = autre; a_rendu = 1;
            }
        }
    }
    exige(a_rendu, "un tampon est rendu au client apres la presentation");

    unsigned char annonce[COMPOSITED_ENTETE + COMPOSITED_TAILLE_TAMPON_RENDU];
    co_pose_entete(annonce, COMPOSITED_TAMPON_RENDU,
                   COMPOSITED_TAILLE_TAMPON_RENDU, 4);
    charge = annonce + COMPOSITED_ENTETE;
    co_pose_u32(charge, 0, surface.id);
    co_pose_u32(charge, 4, rendu);
    co_pose_u32(charge, 8, surface.derniere_trame);
    co_pose_u32(charge, 12, 0);
    exige(sys6(BO_CHANNEL_SEND, (u64)cote_compositeur, (u64)annonce,
               sizeof(annonce), 0, 0, 0) >= 0, "annonce du tampon rendu envoyee");

    unsigned char recu_rendu[COMPOSITED_ENTETE + COMPOSITED_TAILLE_TAMPON_RENDU];
    lu = sys6(BO_CHANNEL_RECV, (u64)cote_client, (u64)recu_rendu,
              sizeof(recu_rendu), 0, 0, (u64)&meta_client);
    exige(lu > 0 && co_genre(recu_rendu) == COMPOSITED_TAMPON_RENDU,
          "le client apprend qu'il peut redessiner");
    exige(co_lit_u32(recu_rendu, COMPOSITED_ENTETE + 4) == rendu,
          "et sur quel tampon");

    /* --- Ce qu'un compositeur doit REFUSER ---------------------------------- */
    exige(surface.proprietaires[tampon] == PROP_AFFICHE,
          "le tampon presente n'appartient plus au client");

    sys6(BO_EVENT_RESET, (u64)trame_prete, 0, 0, 0, 0, 0);
    prets = sys6(BO_WAITSET_POLL, (u64)attente, (u64)evenements, 4, 0, 0, 0);
    exige(prets == 0, "sans nouvelle trame, le compositeur ne se reveille pas");

    /* --- Verdict ------------------------------------------------------------ */
    ecris_nombre("[COMPOSITED] pixels_composes=", pixels_composes);
    ecris_nombre("[COMPOSITED] trames_presentees=", trames_presentees);
    ecris_nombre("[COMPOSITED] echecs=", echecs);

    sys6(BO_HANDLE_CLOSE, (u64)cote_client, 0, 0, 0, 0, 0);
    sys6(BO_HANDLE_CLOSE, (u64)cote_compositeur, 0, 0, 0, 0, 0);
    sys6(BO_HANDLE_CLOSE, (u64)region, 0, 0, 0, 0, 0);

    if (echecs == 0) {
        ecris("COMPOSITED_SLICE_OK\n");
        return 0;
    }
    ecris("COMPOSITED_SLICE_FAIL\n");
    return 1;
}

/* --- BOUCHAUD_BUREAU_RING3_2A/2B : de vraies fenetres -----------------------
 *
 * Lance par le noyau en mode `bureau` quand l'image configure un bureau ring 3
 * (`/bureau-ring3`). Le service recoit :
 *   - `BO_DISPLAY`  : poser des rectangles a l'ecran ;
 *   - `BO_FENETRES` : une capacite `Fenetre` par application BOGU ordinaire,
 *                     lancee par le noyau dans SON processus (du fond vers le
 *                     premier plan) ;
 *   - `BO_BUREAU_SCENARIO` (facultatif) : `deplace-empile` deplace la fenetre
 *     du fond puis la remonte au premier plan (pas d'entrees avant la 2C).
 * Il compose le bureau dans SA region (l'image de l'ecran) par l'algorithme du
 * peintre : sur un rectangle abime, le fond, puis chaque fenetre du fond vers
 * le premier plan -- cadre, puis contenu recopie par le noyau
 * (`bo_fenetre_lit`, bornes jugees). Il ne presente que les rectangles abimes.
 * Il ne voit ni les surfaces, ni les processus des applications.
 *
 * Marqueurs : COMPOSITED_BUREAU_PRET, COMPOSITED_BUREAU_FENETRE,
 * COMPOSITED_BUREAU_PREMIERE_TRAME, COMPOSITED_BUREAU_MESURE,
 * COMPOSITED_BUREAU_REFUS_OK, COMPOSITED_BUREAU_SCENARIO(_FIN),
 * COMPOSITED_BUREAU_CLIENT_MORT, COMPOSITED_BUREAU_BILAN, COMPOSITED_BUREAU_OK.
 */

#define BUREAU_FOND     0x1e3a5fu
#define BUREAU_BORD     0x0b1a2au
#define BUREAU_BARRE    0x2f6fb0u
#define BUREAU_BARRE_INACTIVE 0x46607au
#define BUREAU_BARRE_H  24u
#define BUREAU_BORD_L   2u
#define BUREAU_LIGNE_MAX 4096u
#define FEN_MAX 4

static u32 ecran_l, ecran_h;

struct fen {
    i64 poignee;
    u32 x, y;             /* coin du CONTENU, en pixels ecran */
    u32 l, h;             /* taille du contenu (ce que le client a peint) */
    u32 pid;
    int vivante, visible, minimisee;
    u64 trames;           /* trames NOUVELLES composees (revue #298) */
    u32 livrees;          /* dernier compte de trames livrees lu par la pompe */
};
static struct fen fens[FEN_MAX];
static int nfen;
/* BOUCHAUD_BUREAU_UTILISABLE_V1 : le dock (lanceur) et les noms des
 * applications configurees, par rang (`BO_APPS`). Sans `BO_BUREAU_DOCK`,
 * rien de ceci n'est dessine : les bancs au pixel d'avant restent exacts. */
#define DOCK_H 40u
#define DOCK_BTN_L 170u
#define POIGNEE 14u
#define FERMER_L 22u
static int dock;
static char noms[FEN_MAX][24];
static int vivantes;
static i64 attente_g;
static int ordre[FEN_MAX];   /* ordre[0] : fond ... ordre[nfen-1] : premier plan */
static i64 affichage_g, region_g;
/* BOUCHAUD_SHM_PROJECTION_V1 : l'image de l'ecran projetee dans ce processus
 * (ABI 1.7). Non nulle : remplissages, texte et curseur s'ecrivent en memoire,
 * sans appel systeme ; nulle (noyau plus ancien) : chemin par appels. */
static u32 *ecran_px;
static u64 lit_ns, lit_max, pres_ns, pres_max, trames_total, pixels_total, recompositions;
/* Appels systeme d'ecriture dans la region (remplissages + lignes). */
static u64 appels_region;

struct rect { u32 x, y, l, h; };

static struct rect cadre_de(const struct fen *f)
{
    struct rect r = { f->x - BUREAU_BORD_L, f->y - BUREAU_BARRE_H - BUREAU_BORD_L,
                      f->l + 2 * BUREAU_BORD_L, f->h + BUREAU_BARRE_H + 2 * BUREAU_BORD_L };
    return r;
}

static int intersecte(struct rect a, struct rect b, struct rect *out)
{
    u32 x0 = a.x > b.x ? a.x : b.x, y0 = a.y > b.y ? a.y : b.y;
    u32 x1 = (a.x + a.l) < (b.x + b.l) ? (a.x + a.l) : (b.x + b.l);
    u32 y1 = (a.y + a.h) < (b.y + b.h) ? (a.y + a.h) : (b.y + b.h);
    if (x1 <= x0 || y1 <= y0) return 0;
    out->x = x0; out->y = y0; out->l = x1 - x0; out->h = y1 - y0;
    return 1;
}

/* BOUCHAUD_SHM_RECT_V1 : un rectangle plein en UN appel. Le noyau le
 * remplit sur place (`bo_shm_fill_rect`) : ni copie depuis ce processus, ni
 * allocation noyau. Avant : un `bo_shm_write` par ligne et par segment. */
static i64 remplit(struct rect r, u32 couleur)
{
    if (!r.l || !r.h) return 0;
    if (ecran_px) {
        for (u32 y = r.y; y < r.y + r.h; y++) {
            u32 *ligne = ecran_px + (u64)y * ecran_l + r.x;
            for (u32 x = 0; x < r.l; x++) ligne[x] = couleur;
        }
        return 0;
    }
    appels_region++;
    i64 e = sys6(BO_SHM_FILL_RECT, (u64)region_g, ((u64)r.y * ecran_l + r.x) * 4u, couleur,
                 r.l, r.h, (u64)ecran_l * 4u);
    return e < 0 ? e : 0;
}

/* Un rectangle de couleur, borne a `zone`. */
static void remplit_dans(struct rect a, struct rect zone, u32 couleur)
{
    struct rect i;
    if (intersecte(a, zone, &i)) remplit(i, couleur);
}

/* Un texte (police 5x7, echelle `e`) sur un fond uni, borne a `clip` : une
 * ligne composee localement, puis UNE ecriture par ligne d'ecran. */
static u32 ligne_texte[1024];
static void ecris_texte(u32 x, u32 y, const char *t, unsigned e, u32 encre, u32 fond, struct rect clip)
{
    u32 l = police_largeur(t, e), h = POLICE_H * e;
    if (!l) return;
    if (l > 1024) l = 1024;
    struct rect tr = { x, y, l, h }, i;
    if (!intersecte(tr, clip, &i)) return;
    for (u32 yy = i.y; yy < i.y + i.h; yy++) {
        u32 gy = (yy - y) / e;
        for (u32 xx = i.x; xx < i.x + i.l; xx++) {
            u32 col = (xx - x) / e, ci = col / (POLICE_L + 1), gx = col % (POLICE_L + 1);
            ligne_texte[xx - i.x] = (gx < POLICE_L && police_allume(t[ci], gx, gy)) ? encre : fond;
        }
        if (ecran_px) {
            u32 *dst = ecran_px + (u64)yy * ecran_l + i.x;
            for (u32 k = 0; k < i.l; k++) dst[k] = ligne_texte[k];
            continue;
        }
        appels_region++;
        sys6(BO_SHM_WRITE, (u64)region_g, ((u64)yy * ecran_l + i.x) * 4u, (u64)ligne_texte, (u64)i.l * 4u, 0, 0);
    }
}

static struct rect rect_dock(void)
{
    struct rect d = { 0, ecran_h - DOCK_H, ecran_l, DOCK_H };
    return d;
}

static struct rect bouton_dock(int k)
{
    struct rect b = { 8 + (u32)k * (DOCK_BTN_L + 8), ecran_h - DOCK_H + 5, DOCK_BTN_L, DOCK_H - 10 };
    return b;
}

static int active(void);

/* Couleur d'un bouton du dock : fermee, minimisee, active, ouverte. */
static u32 couleur_dock(int k)
{
    if (!fens[k].vivante) return 0x39404au;
    if (fens[k].minimisee) return 0x7a6420u;
    return active() == k ? 0x2e6fd8u : 0x4a5568u;
}

static void dessine_dock(struct rect r)
{
    struct rect d = rect_dock(), i;
    if (!intersecte(d, r, &i)) return;
    remplit(i, 0x1b222bu);
    for (int k = 0; k < nfen; k++) {
        struct rect b = bouton_dock(k), cb;
        if (!intersecte(b, r, &cb)) continue;
        u32 c = couleur_dock(k);
        remplit(cb, c);
        ecris_texte(b.x + 10, b.y + (b.h - POLICE_H * 2) / 2, noms[k], 2, 0xffffffu, c, cb);
    }
}

struct lecture_fenetre { u32 x, y, l, h, decalage, pas; };

static i64 lit_fenetre(i64 fenetre, i64 region, u32 x, u32 y, u32 l, u32 h, u32 dx, u32 dy)
{
    struct lecture_fenetre d = { x, y, l, h, (dy * ecran_l + dx) * 4u, ecran_l * 4u };
    return sys6(BO_FENETRE_LIT, (u64)fenetre, (u64)region, (u64)&d, 0, 0, 0);
}

static u64 maintenant_ns(void) { return (u64)sys6(BO_TIME_NOW, 0, 0, 0, 0, 0, 0); }

static i64 presente_rect(struct rect r)
{
    struct demande_presentation d = { ecran_l, ecran_h, r.x, r.y, r.l, r.h, r.x, r.y };
    u64 t0 = maintenant_ns();
    i64 p = sys6(BO_DISPLAY_PRESENT, (u64)affichage_g, (u64)region_g, (u64)&d, 0, 0, 0);
    u64 dt = maintenant_ns() - t0;
    pres_ns += dt; if (dt > pres_max) pres_max = dt;
    return p;
}

/* Contenu de la fenetre `f` sur le rectangle ecran `r` (deja dans le contenu). */
static i64 recopie_contenu(struct fen *f, struct rect r)
{
    u64 t0 = maintenant_ns();
    i64 n = lit_fenetre(f->poignee, region_g, r.x - f->x, r.y - f->y, r.l, r.h, r.x, r.y);
    u64 dt = maintenant_ns() - t0;
    lit_ns += dt; if (dt > lit_max) lit_max = dt;
    if (n > 0) pixels_total += (u64)n;
    return n;
}

/* La fenetre ACTIVE : la plus haute fenetre VISIBLE (une fenetre minimisee
 * ou morte au sommet de la pile ne garde pas la barre active), -1 si aucune. */
static int active(void)
{
    for (int k = nfen - 1; k >= 0; k--)
        if (fens[ordre[k]].visible) return ordre[k];
    return -1;
}

static void superpose_curseur(struct rect r);
static void dessine_fermer(const struct fen *f, struct rect r);
static struct rect poignee_de(const struct fen *f);

/* L'algorithme du peintre sur `r`, puis UNE presentation. */
static i64 recompose(struct rect r)
{
    struct rect ecran = { 0, 0, ecran_l, ecran_h };
    if (!intersecte(r, ecran, &r)) return 0;
    recompositions++;
    i64 e = remplit(r, BUREAU_FOND);
    if (e < 0) return e;
    for (int k = 0; k < nfen; k++) {
        struct fen *f = &fens[ordre[k]];
        if (!f->visible) continue;
        struct rect c = cadre_de(f), i;
        if (!intersecte(r, c, &i)) continue;
        int premier_plan = (ordre[k] == active());
        /* Cadre : cinq rectangles pleins bornes a `i` -- bordure haute,
         * basse, gauche et droite, puis la barre (active au premier plan).
         * Memes pixels que l'ancien trace ligne a ligne ; le contenu est
         * recopie ensuite, par-dessus rien d'autre que ce cadre. */
        struct rect contenu = { f->x, f->y, f->l, f->h };
        struct rect haut = { c.x, c.y, c.l, BUREAU_BORD_L };
        struct rect bas = { c.x, f->y + f->h, c.l, BUREAU_BORD_L };
        struct rect gauche = { c.x, f->y - BUREAU_BARRE_H, BUREAU_BORD_L, BUREAU_BARRE_H + f->h };
        struct rect droite = { f->x + f->l, f->y - BUREAU_BARRE_H, BUREAU_BORD_L, BUREAU_BARRE_H + f->h };
        struct rect barre = { f->x, f->y - BUREAU_BARRE_H, f->l, BUREAU_BARRE_H };
        remplit_dans(haut, i, BUREAU_BORD);
        remplit_dans(bas, i, BUREAU_BORD);
        remplit_dans(gauche, i, BUREAU_BORD);
        remplit_dans(droite, i, BUREAU_BORD);
        remplit_dans(barre, i, premier_plan ? BUREAU_BARRE : BUREAU_BARRE_INACTIVE);
        /* Le titre (nom de l'application), si le noyau l'a donne. */
        int indice = ordre[k];
        if (noms[indice][0] && f->l > police_largeur(noms[indice], 2) + FERMER_L + 16) {
            struct rect ct;
            if (intersecte(barre, i, &ct))
                ecris_texte(f->x + 8, f->y - BUREAU_BARRE_H + (BUREAU_BARRE_H - POLICE_H * 2) / 2,
                            noms[indice], 2, 0xffffffu, premier_plan ? BUREAU_BARRE : BUREAU_BARRE_INACTIVE, ct);
        }
        struct rect morceau;
        if (intersecte(i, contenu, &morceau)) recopie_contenu(f, morceau);
        dessine_fermer(f, r);
    }
    if (dock) dessine_dock(r);
    superpose_curseur(r);
    return presente_rect(r);
}

static int rang_de(int indice)
{
    for (int k = 0; k < nfen; k++) if (ordre[k] == indice) return k;
    return -1;
}

/* Une fenetre au-dessus de `indice` -- ou le dock -- recouvre-t-elle `r` ?
 * Le dock est au-dessus de toutes les fenetres : un dommage qui le touche
 * passe par la recomposition complete, jamais par la copie directe (revue
 * #336 : une fenetre glissee sur le dock l'effacait a chaque trame). */
static struct rect rect_dock(void);
static int recouverte(int indice, struct rect r)
{
    struct rect i;
    if (dock && intersecte(r, rect_dock(), &i)) return 1;
    for (int k = rang_de(indice) + 1; k < nfen; k++) {
        struct fen *f = &fens[ordre[k]];
        if (f->visible && intersecte(r, cadre_de(f), &i)) return 1;
    }
    return 0;
}

static void remonte(int indice)
{
    int k = rang_de(indice);
    if (k < 0) return;
    int ancien_haut = active();   /* la fenetre active AVANT, pas le sommet de pile */
    for (; k < nfen - 1; k++) ordre[k] = ordre[k + 1];
    ordre[nfen - 1] = indice;
    recompose(cadre_de(&fens[indice]));
    if (ancien_haut >= 0 && ancien_haut != indice && fens[ancien_haut].visible) {
        struct rect b = { fens[ancien_haut].x, fens[ancien_haut].y - BUREAU_BARRE_H, fens[ancien_haut].l, BUREAU_BARRE_H };
        recompose(b);   /* sa barre devient inactive */
    }
    if (dock) recompose(rect_dock());
}

static void deplace(int indice, u32 nx, u32 ny)
{
    struct fen *f = &fens[indice];
    struct rect avant = cadre_de(f);
    f->x = nx; f->y = ny;
    struct rect apres = cadre_de(f);
    /* Un pas de glisser est court : l'ancien et le nouveau cadre se
     * recouvrent presque entierement. Leur ENVELOPPE se recompose et se
     * presente en une fois (le peintre donne les memes pixels sur n'importe
     * quel rectangle) au lieu de composer et presenter deux fois la partie
     * commune. Deux rectangles seulement si l'enveloppe coute plus. */
    u32 x0 = avant.x < apres.x ? avant.x : apres.x, y0 = avant.y < apres.y ? avant.y : apres.y;
    u32 x1 = avant.x + avant.l > apres.x + apres.l ? avant.x + avant.l : apres.x + apres.l;
    u32 y1 = avant.y + avant.h > apres.y + apres.h ? avant.y + avant.h : apres.y + apres.h;
    u64 enveloppe = (u64)(x1 - x0) * (y1 - y0);
    u64 deux = (u64)avant.l * avant.h + (u64)apres.l * apres.h;
    if (enveloppe <= deux) {
        struct rect e = { x0, y0, x1 - x0, y1 - y0 };
        recompose(e);
    } else {
        recompose(avant);
        recompose(apres);
    }
}

/* Les refus que le noyau doit opposer, une fois une trame connue. */
static void eprouve_refus(i64 fenetre, u32 peint_l, u32 peint_h, u32 fx, u32 fy)
{
    i64 region = region_g, affichage = affichage_g;
    i64 r = lit_fenetre(fenetre, region, 1, 0, peint_l, 1, fx, fy);
    exige(r == -BO_E_INVALID_ARGUMENT, "bureau : lecture au-dela de ce que le client a peint refusee");
    r = lit_fenetre(fenetre, region, 0, peint_h, 1, 1, fx, fy);
    exige(r == -BO_E_INVALID_ARGUMENT, "bureau : ligne sous la surface peinte refusee");
    struct lecture_fenetre geant = { 0, 0, 1, 1, 0xfffffff0u, 4 };
    r = sys6(BO_FENETRE_LIT, (u64)fenetre, (u64)region, (u64)&geant, 0, 0, 0);
    exige(r == -BO_E_INVALID_ARGUMENT, "bureau : destination hors region (debordement u32) refusee");
    struct lecture_fenetre pas_court = { 0, 0, 8, 2, 0, 4 };
    r = sys6(BO_FENETRE_LIT, (u64)fenetre, (u64)region, (u64)&pas_court, 0, 0, 0);
    exige(r == -BO_E_INVALID_ARGUMENT, "bureau : pas plus court qu'une ligne refuse");
    i64 lecture_seule = sys6(BO_HANDLE_DUP, (u64)region, BO_RIGHT_READ, 0, 0, 0, 0);
    exige(lecture_seule > 0, "bureau : region dupliquee en lecture seule");
    r = lit_fenetre(fenetre, lecture_seule, 0, 0, 1, 1, fx, fy);
    exige(r == -BO_E_ACCESS_DENIED, "bureau : ecriture dans une region sans droit WRITE refusee");
    sys6(BO_HANDLE_CLOSE, (u64)lecture_seule, 0, 0, 0, 0, 0);
    r = lit_fenetre(affichage, region, 0, 0, 1, 1, fx, fy);
    exige(r == -BO_E_ACCESS_DENIED, "bureau : la capacite d'affichage ne sert pas de fenetre");
    r = sys6(BO_HANDLE_DUP, (u64)fenetre, BO_RIGHT_READ, 0, 0, 0, 0);
    exige(r < 0, "bureau : la capacite fenetre ne se duplique pas");
    r = sys6(BO_FENETRE_POMPE, (u64)fenetre, 0xffff800000000000UL, 0, 0, 0, 0);
    exige(r == -BO_E_FAULT, "bureau : etat vers une adresse noyau refuse");
    struct lecture_fenetre *invalide = (struct lecture_fenetre *)0x10;
    r = sys6(BO_FENETRE_LIT, (u64)fenetre, (u64)region, (u64)invalide, 0, 0, 0);
    exige(r == -BO_E_FAULT, "bureau : demande a une adresse invalide refusee");
    /* BOUCHAUD_ENTREES_RING3_V1 : les bornes du routage d'entrees. Aucun de
     * ces appels ne livre quoi que ce soit au client. */
    r = sys6(BO_FENETRE_ENTREE, (u64)fenetre, 9, 0, 0, 0, 0);
    exige(r == -BO_E_INVALID_ARGUMENT, "entrees : genre inconnu refuse");
    r = sys6(BO_FENETRE_ENTREE, (u64)fenetre, 1, 0, 0, 8, 0);
    exige(r == -BO_E_INVALID_ARGUMENT, "entrees : boutons hors des trois bits refuses");
    r = sys6(BO_FENETRE_ENTREE, (u64)fenetre, 1, 0x80000000UL, 0, 0, 0);
    exige(r == -BO_E_INVALID_ARGUMENT, "entrees : coordonnee hors i32 refusee");
    r = sys6(BO_FENETRE_ENTREE, (u64)fenetre, 3, 0, 0x110000, 0, 1);
    exige(r == -BO_E_INVALID_ARGUMENT, "entrees : point de code hors Unicode refuse");
    r = sys6(BO_FENETRE_ENTREE, (u64)fenetre, 3, 0, 97, 0, 2);
    exige(r == -BO_E_INVALID_ARGUMENT, "entrees : appui hors {0,1} refuse");
    r = sys6(BO_FENETRE_ENTREE, (u64)fenetre, 2, 0, 0, 0, 0);
    exige(r == -BO_E_INVALID_ARGUMENT, "entrees : molette sans cran refusee");
    r = sys6(BO_FENETRE_ENTREE, (u64)affichage, 1, 0, 0, 0, 0);
    exige(r == -BO_E_ACCESS_DENIED, "entrees : la capacite d'affichage ne sert pas de fenetre");
    r = sys6(BO_DISPLAY_ENTREES, (u64)fenetre, 0, 1, 0, 0, 0);
    exige(r == -BO_E_ACCESS_DENIED, "entrees : une fenetre ne lit pas les entrees");
    r = sys6(BO_DISPLAY_ENTREES, (u64)affichage, 0xffff800000000000UL, 1, 0, 0, 0);
    exige(r == -BO_E_FAULT, "entrees : tampon a une adresse noyau refuse");
    /* BOUCHAUD_SHM_RECT_V1 : les bornes du remplissage rectangulaire. */
    r = sys6(BO_SHM_FILL_RECT, (u64)region, 0, 0, 0, 1, 4);
    exige(r == -BO_E_INVALID_ARGUMENT, "region : remplissage vide refuse");
    r = sys6(BO_SHM_FILL_RECT, (u64)region, 0, 1UL << 32, 1, 1, 4);
    exige(r == -BO_E_INVALID_ARGUMENT, "region : couleur hors 32 bits refusee");
    r = sys6(BO_SHM_FILL_RECT, (u64)region, 0, 0, 8, 2, 4);
    exige(r == -BO_E_INVALID_ARGUMENT, "region : pas plus court qu'une ligne refuse");
    r = sys6(BO_SHM_FILL_RECT, (u64)region, (u64)ecran_l * ecran_h * 4u - 3u, 0, 1, 1, 4);
    exige(r == -BO_E_INVALID_ARGUMENT, "region : remplissage au-dela de la region refuse");
    r = sys6(BO_SHM_FILL_RECT, (u64)region, 0, 0, 1, 0x4000000000000001UL, 4);
    exige(r == -BO_E_INVALID_ARGUMENT, "region : debordement de (lignes - 1) * pas refuse");
    lecture_seule = sys6(BO_HANDLE_DUP, (u64)region, BO_RIGHT_READ, 0, 0, 0, 0);
    r = sys6(BO_SHM_FILL_RECT, (u64)lecture_seule, 0, 0, 1, 1, 4);
    exige(r == -BO_E_ACCESS_DENIED, "region : remplissage sans droit WRITE refuse");
    sys6(BO_HANDLE_CLOSE, (u64)lecture_seule, 0, 0, 0, 0, 0);
    r = sys6(BO_SHM_FILL_RECT, (u64)affichage, 0, 0, 1, 1, 4);
    exige(r == -BO_E_ACCESS_DENIED, "region : la capacite d'affichage n'est pas une region");
    if (echecs == 0) ecris("COMPOSITED_BUREAU_REFUS_OK\n");
}

/* Place la fenetre `i` (taille connue) : en cascade, dans l'ecran. */
static void place(int i)
{
    struct fen *f = &fens[i];
    u32 x = 40 + (u32)i * 420, y = 40 + BUREAU_BARRE_H + BUREAU_BORD_L + (u32)i * 190;
    if (x + f->l + BUREAU_BORD_L > ecran_l) x = ecran_l > f->l + BUREAU_BORD_L ? ecran_l - f->l - BUREAU_BORD_L : BUREAU_BORD_L;
    if (y + f->h + BUREAU_BORD_L > ecran_h) y = ecran_h > f->h + BUREAU_BORD_L ? ecran_h - f->h - BUREAU_BORD_L : BUREAU_BARRE_H + BUREAU_BORD_L;
    if (x < BUREAU_BORD_L) x = BUREAU_BORD_L;
    if (y < BUREAU_BARRE_H + BUREAU_BORD_L) y = BUREAU_BARRE_H + BUREAU_BORD_L;
    f->x = x; f->y = y;
}

/* `COMPOSITED_BUREAU_TRAMES fenetre=I pid=P trames=N`, en UNE ecriture. */
static void ajoute_nombre(char *t, unsigned long *n, u64 v)
{
    char c[24]; int k = 0;
    if (v == 0) c[k++] = '0';
    while (v) { c[k++] = (char)('0' + v % 10); v /= 10; }
    while (k && *n < 180) t[(*n)++] = c[--k];
}

static void ajoute_texte(char *t, unsigned long *n, const char *s)
{
    while (*s && *n < 180) t[(*n)++] = *s++;
}

static void publie_trames(int i)
{
    char t[192]; unsigned long n = 0;
    ajoute_texte(t, &n, "COMPOSITED_BUREAU_TRAMES fenetre=");
    ajoute_nombre(t, &n, (u64)i);
    ajoute_texte(t, &n, " pid=");
    ajoute_nombre(t, &n, fens[i].pid);
    ajoute_texte(t, &n, " trames=");
    ajoute_nombre(t, &n, fens[i].trames);
    ajoute_texte(t, &n, fens[i].vivante ? " vivante=1\n" : " vivante=0\n");
    t[n] = 0;
    ecris(t);
}

static void publie_fenetre(int i, const char *etiquette)
{
    struct fen *f = &fens[i];
    ecris_nombre(etiquette, i);
    ecris_nombre("[COMPOSITED] pid=", f->pid);
    ecris_nombre("[COMPOSITED] x=", f->x);
    ecris_nombre("[COMPOSITED] y=", f->y);
    ecris_nombre("[COMPOSITED] l=", f->l);
    ecris_nombre("[COMPOSITED] h=", f->h);
    ecris_nombre("[COMPOSITED] rang=", rang_de(i));
}

/* La valeur de la variable `nom` (« NOM= »), ou 0. */
static const char *variable_texte(u64 *pile, const char *nom)
{
    u64 argc = pile[0];
    char **envp = (char **)(pile + 1 + argc + 1);
    for (; *envp; envp++) {
        const char *e = *envp, *c = nom;
        while (*c && *e == *c) { e++; c++; }
        if (!*c) return e;
    }
    return 0;
}

/* BOUCHAUD_BUREAU_UTILISABLE_V1 : `BO_APPS=nom0,nom1,...` (toutes les
 * applications configurees, par rang) et `BO_RANGS=r0,r1,...` (le rang de
 * chaque capacite de `BO_FENETRES`). Les fenetres sont alors indexees PAR
 * RANG : `fens[rang]`, vide tant que l'application n'est pas lancee.
 * Rend le nombre d'applications (0 : pas de dock). */
static int lit_apps(u64 *pile, i64 *poignees, int n)
{
    const char *a = variable_texte(pile, "BO_APPS="), *r = variable_texte(pile, "BO_RANGS=");
    if (!a || !r || !variable_texte(pile, "BO_BUREAU_DOCK=1")) return 0;
    int napps = 0;
    while (*a && napps < FEN_MAX) {
        int k = 0;
        while (*a && *a != ',') { if (k < 23) noms[napps][k++] = *a; a++; }
        noms[napps][k] = 0;
        napps++;
        if (*a == ',') a++;
    }
    for (int i = 0; i < napps; i++) { fens[i].poignee = 0; ordre[i] = i; }
    for (int j = 0; j < n && *r; j++) {
        int rang = 0;
        while (*r >= '0' && *r <= '9') rang = rang * 10 + (*r++ - '0');
        if (*r == ',') r++;
        if (rang < napps) fens[rang].poignee = poignees[j];
    }
    return napps;
}

/* `BO_FENETRES=h1,h2,...` dans l'environnement. */
static int lit_fenetres(u64 *pile)
{
    u64 argc = pile[0];
    char **envp = (char **)(pile + 1 + argc + 1);
    for (; *envp; envp++) {
        const char *e = *envp, *c = "BO_FENETRES=";
        while (*c && *e == *c) { e++; c++; }
        if (*c) continue;
        while (*e && nfen < FEN_MAX) {
            i64 v = 0; int chiffres = 0;
            while (*e >= '0' && *e <= '9') { v = v * 10 + (*e++ - '0'); chiffres++; }
            if (!chiffres) return 0;
            fens[nfen].poignee = v; ordre[nfen] = nfen; nfen++;
            if (*e == ',') e++; else if (*e) return 0;
        }
        return nfen;
    }
    return 0;
}

/* 0 : aucun ; 1 : `deplace-empile` ; 2 : `complet` (deplace-empile, puis
 * redimensionnement, minimisation, restauration, fermeture, relance). */
static int scenario_de(u64 *pile)
{
    u64 argc = pile[0];
    char **envp = (char **)(pile + 1 + argc + 1);
    for (; *envp; envp++) {
        const char *noms[2] = { "BO_BUREAU_SCENARIO=deplace-empile", "BO_BUREAU_SCENARIO=complet" };
        for (int k = 0; k < 2; k++) {
            const char *e = *envp, *c = noms[k];
            while (*c && *e == *c) { e++; c++; }
            if (!*c && !*e) return k + 1;
        }
    }
    return 0;
}

/* La barre de titre de la fenetre `i` (pour un changement de fenetre active). */
static void recompose_barre(int i)
{
    if (i < 0 || !fens[i].visible) return;
    struct rect b = { fens[i].x, fens[i].y - BUREAU_BARRE_H, fens[i].l, BUREAU_BARRE_H };
    recompose(b);
}

static void minimise(int i)
{
    struct fen *f = &fens[i];
    if (!f->visible) return;
    f->visible = 0; f->minimisee = 1;
    recompose(cadre_de(f));
    recompose_barre(active());   /* la fenetre qui devient active */
    if (dock) recompose(rect_dock());
    ecris_nombre("COMPOSITED_BUREAU_MINIMISE fenetre=", i);
}

static void restaure(int i)
{
    struct fen *f = &fens[i];
    if (!f->minimisee) return;
    int avant = active();
    f->minimisee = 0; f->visible = 1;
    recompose(cadre_de(f));
    if (avant != active()) recompose_barre(avant);   /* elle cesse d'etre active */
    if (dock) recompose(rect_dock());
    publie_fenetre(i, "COMPOSITED_BUREAU_RESTAURE fenetre=");
}

/* ===========================================================================
 * BOUCHAUD_ENTREES_RING3_V1 -- tranche 3 : la souris et le clavier.
 *
 * Le noyau garde le pilote ; il rend au compositeur, sur la capacite
 * d'affichage, l'etat souris et les transitions de touche
 * (`bo_display_entrees`). Le compositeur fait ce qu'un bureau fait :
 *   - un curseur, dessine dans SA surface (aucun curseur noyau) ;
 *   - un clic remonte la fenetre et lui donne le foyer ;
 *   - la barre de titre se tire (deplacement) ; la case rouge ferme ;
 *   - le contenu recoit pointeur et molette, en coordonnees du contenu ;
 *   - le clavier va a la fenetre active, et a elle seule.
 * Chaque entree routee passe par `bo_fenetre_entree` : le noyau ecrit le
 * message du protocole GUI au client. Un client mort ne recoit rien et ne
 * fige rien : ses entrees sont refusees (PeerClosed), le bureau continue.
 *
 * Le curseur et la case de fermeture n'apparaissent qu'a la PREMIERE entree
 * reelle : un banc qui ne touche ni souris ni clavier voit exactement l'ecran
 * d'avant (captures jugees au pixel inchangees).
 * ========================================================================= */

#define ENTREE_TOUCHES_MAX 32
#define ENTREE_POINTEUR 1
#define ENTREE_MOLETTE  2
#define ENTREE_TOUCHE   3
#define FERMER_COULEUR 0xc0392bu
#define CUR_L 12u
#define CUR_H 19u

static const char *const curseur_forme[CUR_H] = {
    "X...........", "XX..........", "XOX.........", "XOOX........",
    "XOOOX.......", "XOOOOX......", "XOOOOOX.....", "XOOOOOOX....",
    "XOOOOOOOX...", "XOOOOOOOOX..", "XOOOOOOOOOX.", "XOOOOOOXXXXX",
    "XOOOXOOX....", "XOOXXOOX....", "XOX..XOOX...", "XX...XOOX...",
    "X.....XOOX..", "......XOOX..", ".......XX...",
};

static int interactif;            /* une entree reelle a ete vue */
static int cur_visible;
static u32 cur_x, cur_y;
static u32 boutons_prec;
static int glisse = -1;           /* fenetre tiree par sa barre */
static i64 prise_dx, prise_dy;   /* signe : la prise est AU-DESSUS du contenu */
static int capture = -1;          /* fenetre qui a recu l'appui dans son contenu */
static u32 changements_vus;
static int changements_init;
static u64 entrees_routees, entrees_refusees, touches_routees;
static u64 dernier_deplacement_ns;
/* Tous les pas du glisser en cours : nombre, somme, pire, appels a la region. */
static u64 depl_pas, depl_somme_ns, depl_max_ns, depl_appels, depl_lit_ns, depl_pres_ns;

static struct rect rect_curseur(void)
{
    struct rect r = { cur_x, cur_y, CUR_L, CUR_H };
    return r;
}

/* Le curseur, par-dessus ce qui vient d'etre compose dans `r`. */
static void superpose_curseur(struct rect r)
{
    if (!cur_visible) return;
    struct rect c = rect_curseur(), i, ecran = { 0, 0, ecran_l, ecran_h };
    if (!intersecte(c, ecran, &c) || !intersecte(r, c, &i)) return;
    u32 ligne[CUR_L];
    for (u32 y = i.y; y < i.y + i.h; y++) {
        u64 decalage = ((u64)y * ecran_l + i.x) * 4u;
        if (ecran_px) {
            u32 *px = ecran_px + (u64)y * ecran_l;
            const char *forme = curseur_forme[y - cur_y];
            for (u32 x = i.x; x < i.x + i.l; x++) {
                char p = forme[x - cur_x];
                if (p == 'X') px[x] = 0x000000u;
                else if (p == 'O') px[x] = 0xffffffu;
            }
            continue;
        }
        if (sys6(BO_SHM_READ, (u64)region_g, decalage, (u64)ligne, (u64)i.l * 4u, 0, 0) < 0) return;
        const char *forme = curseur_forme[y - cur_y];
        for (u32 x = i.x; x < i.x + i.l; x++) {
            char p = forme[x - cur_x];
            if (p == 'X') ligne[x - i.x] = 0x000000u;
            else if (p == 'O') ligne[x - i.x] = 0xffffffu;
        }
        appels_region++;
        sys6(BO_SHM_WRITE, (u64)region_g, decalage, (u64)ligne, (u64)i.l * 4u, 0, 0);
    }
}

/* La case de fermeture, dans la barre (seulement une fois interactif). */
static struct rect case_fermer(const struct fen *f)
{
    struct rect r = { f->x + f->l - FERMER_L + 4, f->y - BUREAU_BARRE_H + 4, FERMER_L - 8, BUREAU_BARRE_H - 8 };
    if (f->l < FERMER_L + 8) r.l = 0;
    return r;
}

static void dessine_fermer(const struct fen *f, struct rect r)
{
    if (!interactif) return;
    if (dock) {
        /* La poignee : trois traits obliques dans le coin bas-droit. */
        struct rect p = poignee_de(f);
        for (u32 k = 0; k < 3; k++) {
            struct rect t = { p.x + POIGNEE - 4 - 4 * k, p.y + POIGNEE - 4, 3, 3 };
            struct rect u = { p.x + POIGNEE - 4, p.y + POIGNEE - 4 - 4 * k, 3, 3 };
            remplit_dans(t, r, 0x9fb3c8u);
            remplit_dans(u, r, 0x9fb3c8u);
        }
    }
    struct rect c = case_fermer(f), i;
    if (!c.l || !intersecte(c, r, &i)) return;
    remplit(i, FERMER_COULEUR);
}

enum { ZONE_AUCUNE, ZONE_CONTENU, ZONE_BARRE, ZONE_FERMER, ZONE_BORD, ZONE_POIGNEE };

/* Coin bas-droit du cadre : la poignee de redimensionnement (mode dock). */
static struct rect poignee_de(const struct fen *f)
{
    struct rect r = { f->x + f->l + BUREAU_BORD_L - POIGNEE, f->y + f->h + BUREAU_BORD_L - POIGNEE, POIGNEE, POIGNEE };
    return r;
}

static int contient(struct rect r, u32 x, u32 y)
{
    return x >= r.x && y >= r.y && x < r.x + r.l && y < r.y + r.h;
}

/* La fenetre visible la plus haute sous (x, y), et la zone touchee. */
static int sous_pointeur(u32 x, u32 y, int *zone)
{
    for (int k = nfen - 1; k >= 0; k--) {
        struct fen *f = &fens[ordre[k]];
        if (!f->visible || !contient(cadre_de(f), x, y)) continue;
        struct rect contenu = { f->x, f->y, f->l, f->h };
        struct rect barre = { f->x, f->y - BUREAU_BARRE_H, f->l, BUREAU_BARRE_H };
        if (dock && contient(poignee_de(f), x, y)) *zone = ZONE_POIGNEE;
        else if (contient(contenu, x, y)) *zone = ZONE_CONTENU;
        else if (contient(barre, x, y)) *zone = x + FERMER_L >= f->x + f->l ? ZONE_FERMER : ZONE_BARRE;
        else *zone = ZONE_BORD;
        return ordre[k];
    }
    *zone = ZONE_AUCUNE;
    return -1;
}

/* Coordonnee d'ecran relative a une origine, SIGNEE puis etendue sur 64
 * bits : un pointeur a gauche ou au-dessus du contenu donne un negatif que
 * le noyau accepte (i32), jamais un u32 replie qu'il refuse (revue #335). */
static u64 relatif(u32 a, u32 origine)
{
    return (u64)(i64)((i64)a - (i64)origine);
}

static void route(int i, u64 genre, u64 a, u64 b, u64 c, u64 d)
{
    if (i < 0 || !fens[i].vivante) return;
    i64 r = sys6(BO_FENETRE_ENTREE, (u64)fens[i].poignee, genre, a, b, c, d);
    if (r < 0) entrees_refusees++; else entrees_routees++;
}

/* Le foyer passe de `avant` a `apres` : chacun l'apprend par Configure. */
static void foyer(int avant, int apres)
{
    if (avant == apres) return;
    if (avant >= 0 && fens[avant].vivante && fens[avant].l && fens[avant].h)
        sys6(BO_FENETRE_CONFIGURE, (u64)fens[avant].poignee, fens[avant].l, fens[avant].h, 0, 0, 0);
    if (apres >= 0 && fens[apres].vivante && fens[apres].l && fens[apres].h)
        sys6(BO_FENETRE_CONFIGURE, (u64)fens[apres].poignee, fens[apres].l, fens[apres].h, 1, 0, 0);
    ecris_nombre("COMPOSITED_ENTREE_FOYER fenetre=", apres);
}

static void devient_interactif(int souris, i64 touches, u32 changements, int molette)
{
    if (interactif) return;
    interactif = 1;
    /* Les cases de fermeture apparaissent : chaque barre est recomposee. */
    for (int k = 0; k < nfen; k++)
        if (fens[k].visible) {
            struct rect b = { fens[k].x, fens[k].y - BUREAU_BARRE_H, fens[k].l, BUREAU_BARRE_H };
            recompose(b);
        }
    /* La cause, pour qu'un passage sans geste reel se diagnostique. */
    char t[160]; unsigned long n = 0;
    ajoute_texte(t, &n, "COMPOSITED_ENTREES_INTERACTIF souris=");
    ajoute_nombre(t, &n, (u64)souris);
    ajoute_texte(t, &n, " touches=");
    ajoute_nombre(t, &n, (u64)touches);
    ajoute_texte(t, &n, " changements=");
    ajoute_nombre(t, &n, changements);
    ajoute_texte(t, &n, " molette=");
    ajoute_nombre(t, &n, (u64)(molette < 0 ? -molette : molette));
    ajoute_texte(t, &n, "\n");
    t[n] = 0;
    ecris(t);
}

static void bouge_curseur(u32 x, u32 y)
{
    if (cur_visible && x == cur_x && y == cur_y) return;
    struct rect avant = rect_curseur();
    int etait = cur_visible;
    cur_x = x; cur_y = y; cur_visible = 1;
    if (etait) recompose(avant);
    recompose(rect_curseur());
}

static void publie_entree(const char *etiquette, int i, u32 x, u32 y)
{
    char t[192]; unsigned long n = 0;
    ajoute_texte(t, &n, etiquette);
    ajoute_nombre(t, &n, (u64)(i < 0 ? 999 : i));
    ajoute_texte(t, &n, " x=");
    ajoute_nombre(t, &n, x);
    ajoute_texte(t, &n, " y=");
    ajoute_nombre(t, &n, y);
    ajoute_texte(t, &n, "\n");
    t[n] = 0;
    ecris(t);
}

/* BOUCHAUD_BUREAU_UTILISABLE_V1 : un clic sur le dock. Fermee -> le noyau
 * lance l'application configuree a ce rang (et rien d'autre) ; minimisee ->
 * restauree ; ouverte -> premier plan, ou minimisee si deja active. */
static void clic_dock(u32 x, u32 y)
{
    for (int k = 0; k < nfen; k++) {
        if (!contient(bouton_dock(k), x, y)) continue;
        struct fen *f = &fens[k];
        if (!f->vivante) {
            i64 h = sys6(BO_DISPLAY_RELANCE_CLIENT, (u64)affichage_g, (u64)k, 0, 0, 0, 0);
            if (h <= 0) { ecris_nombre("COMPOSITED_DOCK_REFUS erreur=", h); return; }
            f->poignee = h; f->pid = 0; f->vivante = 1; f->visible = 0; f->minimisee = 0;
            f->trames = 0; f->livrees = 0;
            sys6(BO_WAITSET_ADD, (u64)attente_g, (u64)h, (u64)k + 1, 0, 0, 0);
            vivantes++;
            remonte(k);   /* au premier plan des qu'elle peint */
            ecris_ligne("COMPOSITED_DOCK_LANCE app=", noms[k]);
        } else if (f->minimisee) {
            int avant = active();
            restaure(k);
            remonte(k);
            foyer(avant, k);
            ecris_ligne("COMPOSITED_DOCK_RESTAURE app=", noms[k]);
        } else if (f->visible) {
            if (active() == k) {
                minimise(k);
                ecris_ligne("COMPOSITED_DOCK_MINIMISE app=", noms[k]);
            } else {
                int avant = active();
                remonte(k);
                foyer(avant, k);
                ecris_ligne("COMPOSITED_DOCK_PREMIER_PLAN app=", noms[k]);
            }
        }
        recompose(rect_dock());
        return;
    }
}

static int faute_f12;             /* BO_COMPOSITED_FAUTE_F12=1 (banc de reprise) */
static int redim = -1;            /* fenetre saisie par sa poignee */
static u32 redim_x0, redim_y0, redim_l0, redim_h0;

/* Une lecture des entrees, et leur routage. Rend le nombre d'evenements. */
static int traite_entrees(void)
{
    static unsigned char tampon[24 + ENTREE_TOUCHES_MAX * 16];
    i64 n = sys6(BO_DISPLAY_ENTREES, (u64)affichage_g, (u64)tampon, ENTREE_TOUCHES_MAX, 0, 0, 0);
    if (n < 0) return 0;
    u32 x = co_lit_u32(tampon, 0), y = co_lit_u32(tampon, 4), boutons = co_lit_u32(tampon, 8);
    int molette = (int)co_lit_u32(tampon, 12);
    u32 changements = co_lit_u32(tampon, 20);
    if (!changements_init) { changements_init = 1; changements_vus = changements; }
    int souris = changements != changements_vus || molette != 0;
    changements_vus = changements;
    if (!souris && n == 0) return 0;
    devient_interactif(souris, n, changements, molette);
    if (x >= ecran_l) x = ecran_l - 1;
    if (y >= ecran_h) y = ecran_h - 1;

    int evenements = 0;
    if (souris) {
        int zone, i = sous_pointeur(x, y, &zone);
        u32 gauche = boutons & 1u, gauche_prec = boutons_prec & 1u;
        if (gauche && !gauche_prec) {
            /* Appui : remonter, donner le foyer, puis agir selon la zone. */
            if (dock && y >= ecran_h - DOCK_H) {
                clic_dock(x, y);
            } else if (i >= 0) {
                int avant = active();
                if (i != avant) { remonte(i); foyer(avant, i); }
                if (zone == ZONE_FERMER) {
                    sys6(BO_FENETRE_FERME, (u64)fens[i].poignee, 0, 0, 0, 0, 0);
                    publie_entree("COMPOSITED_ENTREE_FERME fenetre=", i, x, y);
                } else if (zone == ZONE_POIGNEE) {
                    redim = i; redim_x0 = x; redim_y0 = y; redim_l0 = fens[i].l; redim_h0 = fens[i].h;
                    publie_entree("COMPOSITED_ENTREE_POIGNEE fenetre=", i, x, y);
                } else if (zone == ZONE_BARRE) {
                    glisse = i; prise_dx = (i64)x - (i64)fens[i].x; prise_dy = (i64)y - (i64)fens[i].y;
                    publie_entree("COMPOSITED_ENTREE_PRISE fenetre=", i, x, y);
                } else if (zone == ZONE_CONTENU) {
                    capture = i;
                    route(i, ENTREE_POINTEUR, x - fens[i].x, y - fens[i].y, boutons, 0);
                    publie_entree("COMPOSITED_ENTREE_CLIC fenetre=", i, x - fens[i].x, y - fens[i].y);
                }
            }
        } else if (glisse >= 0 && gauche) {
            /* Tirer : la barre suit le pointeur, sans quitter l'ecran. */
            struct fen *f = &fens[glisse];
            i64 nx = (i64)x - prise_dx, ny = (i64)y - prise_dy;
            i64 min_y = BUREAU_BARRE_H + BUREAU_BORD_L;
            if (nx < (i64)BUREAU_BORD_L) nx = BUREAU_BORD_L;
            if (ny < min_y) ny = min_y;
            if (nx > (i64)ecran_l - 40) nx = (i64)ecran_l - 40;
            if (ny > (i64)ecran_h - 20) ny = (i64)ecran_h - 20;
            if ((u32)nx != f->x || (u32)ny != f->y) {
                u64 t0 = maintenant_ns(), a0 = appels_region, l0 = lit_ns, p0 = pres_ns;
                deplace(glisse, (u32)nx, (u32)ny);
                dernier_deplacement_ns = maintenant_ns() - t0;
                depl_pas++;
                depl_somme_ns += dernier_deplacement_ns;
                if (dernier_deplacement_ns > depl_max_ns) depl_max_ns = dernier_deplacement_ns;
                depl_appels += appels_region - a0;
                depl_lit_ns += lit_ns - l0;
                depl_pres_ns += pres_ns - p0;
            }
        } else if (!gauche && gauche_prec) {
            /* Relachement : fin du glisser, ou du clic dans un contenu. */
            if (redim >= 0) {
                /* Nouvelle zone utile : le noyau la borne a l'allocation et
                 * l'annonce au client (Configure) ; le client repeint a sa
                 * nouvelle taille, la pompe recompose l'ancien et le nouveau
                 * cadre. */
                i64 nl = (i64)redim_l0 + ((i64)x - (i64)redim_x0);
                i64 nh = (i64)redim_h0 + ((i64)y - (i64)redim_y0);
                if (nl < 160) nl = 160;
                if (nh < 120) nh = 120;
                if (nl > (i64)ecran_l) nl = ecran_l;
                if (nh > (i64)ecran_h) nh = ecran_h;
                i64 z = sys6(BO_FENETRE_CONFIGURE, (u64)fens[redim].poignee, (u64)nl, (u64)nh, 1, 0, 0);
                if (z > 0)
                    publie_entree("COMPOSITED_ENTREE_REDIM fenetre=", redim, (u32)((u64)z >> 32), (u32)((u64)z & 0xffffffffu));
                else
                    ecris_nombre("COMPOSITED_ENTREE_REDIM_REFUS erreur=", z);
                redim = -1;
            }
            if (glisse >= 0) {
                publie_entree("COMPOSITED_ENTREE_DEPOSE fenetre=", glisse, fens[glisse].x, fens[glisse].y);
                ecris_nombre("[COMPOSITED] deplacement_us=", (i64)(dernier_deplacement_ns / 1000));
                {
                    char t[192]; unsigned long n = 0;
                    ajoute_texte(t, &n, "COMPOSITED_GLISSER_MESURE pas=");
                    ajoute_nombre(t, &n, depl_pas);
                    ajoute_texte(t, &n, " moyen_us=");
                    ajoute_nombre(t, &n, depl_pas ? depl_somme_ns / depl_pas / 1000 : 0);
                    ajoute_texte(t, &n, " max_us=");
                    ajoute_nombre(t, &n, depl_max_ns / 1000);
                    ajoute_texte(t, &n, " appels_region_par_pas=");
                    ajoute_nombre(t, &n, depl_pas ? depl_appels / depl_pas : 0);
                    /* Ventilation : copie du contenu des clients, presentation. */
                    ajoute_texte(t, &n, " copie_us=");
                    ajoute_nombre(t, &n, depl_pas ? depl_lit_ns / depl_pas / 1000 : 0);
                    ajoute_texte(t, &n, " presentation_us=");
                    ajoute_nombre(t, &n, depl_pas ? depl_pres_ns / depl_pas / 1000 : 0);
                    ajoute_texte(t, &n, "\n");
                    t[n] = 0;
                    ecris(t);
                }
                depl_pas = depl_somme_ns = depl_max_ns = depl_appels = depl_lit_ns = depl_pres_ns = 0;
                publie_fenetre(glisse, "COMPOSITED_BUREAU_FENETRE indice=");
                glisse = -1;
            }
            if (capture >= 0 && fens[capture].visible) {
                route(capture, ENTREE_POINTEUR, relatif(x, fens[capture].x), relatif(y, fens[capture].y), boutons, 0);
            }
            capture = -1;
        } else {
            /* Survol (ou appui maintenu dans un contenu) : au contenu concerne. */
            int cible = capture >= 0 ? capture : (zone == ZONE_CONTENU ? i : -1);
            if (cible >= 0 && fens[cible].visible)
                route(cible, ENTREE_POINTEUR, relatif(x, fens[cible].x), relatif(y, fens[cible].y), boutons, 0);
        }
        if (molette != 0 && zone == ZONE_CONTENU && i >= 0)
            route(i, ENTREE_MOLETTE, (u64)(i64)molette, relatif(x, fens[i].x), relatif(y, fens[i].y), 0);
        boutons_prec = boutons;
        bouge_curseur(x, y);
        evenements++;
    }
    /* Le clavier : a la fenetre active, et a elle seule. */
    int cible = active();
    for (i64 k = 0; k < n; k++) {
        const unsigned char *t = tampon + 24 + k * 16;
        u32 code = co_lit_u32(t, 0), unicode = co_lit_u32(t, 4), mods = co_lit_u32(t, 8), appui = co_lit_u32(t, 12);
        if (faute_f12 && appui && code == 15 && unicode == 12) {
            /* BOUCHAUD_REPRISE_COMPOSITEUR_V1 : banc de reprise. Une VRAIE
             * faute de page, que le noyau doit voir et reparer. */
            ecris("COMPOSITED_FAUTE_VOLONTAIRE touche=F12\n");
            *(volatile u32 *)0 = 1;
        }
        if (cible >= 0) {
            route(cible, ENTREE_TOUCHE, code, unicode, mods, appui);
            touches_routees++;
            if (appui) {
                char ligne[96]; unsigned long m = 0;
                ajoute_texte(ligne, &m, "COMPOSITED_ENTREE_TOUCHE fenetre=");
                ajoute_nombre(ligne, &m, (u64)cible);
                ajoute_texte(ligne, &m, " code=");
                ajoute_nombre(ligne, &m, code);
                ajoute_texte(ligne, &m, " unicode=");
                ajoute_nombre(ligne, &m, unicode);
                ajoute_texte(ligne, &m, "\n");
                ligne[m] = 0;
                ecris(ligne);
            }
        }
        evenements++;
    }
    return evenements;
}

static int bureau(i64 affichage, u64 *pile)
{
    affichage_g = affichage;
    int lancees = lit_fenetres(pile);
    if (lancees < 0) lancees = 0;
    faute_f12 = variable_texte(pile, "BO_COMPOSITED_FAUTE_F12=1") != 0;
    if (variable_texte(pile, "BO_BUREAU_DOCK=1")) {
        i64 p[FEN_MAX];
        for (int j = 0; j < lancees; j++) p[j] = fens[j].poignee;
        int napps = lit_apps(pile, p, lancees);
        if (napps > 0) { dock = 1; nfen = napps; }
    }
    if (nfen <= 0) { ecris("COMPOSITED_BUREAU_FAIL raison=fenetres\n"); return 1; }
    int scenario = scenario_de(pile);
    u64 attente_etape = 0;   /* instant (ns) de l'etape suivante du scenario complet */
    i64 dims = sys6(BO_DISPLAY_INFO, (u64)affichage, 0, 0, 0, 0, 0);
    exige(dims > 0, "bureau : taille de l'ecran connue");
    if (dims <= 0) { ecris("COMPOSITED_BUREAU_FAIL raison=ecran\n"); return 1; }
    ecran_l = (u32)((u64)dims >> 32); ecran_h = (u32)((u64)dims & 0xffffffffu);
    if (ecran_l > BUREAU_LIGNE_MAX || ecran_l < 800 || ecran_h < 600) {
        ecris_nombre("COMPOSITED_BUREAU_FAIL raison=ecran-hors-gabarit l=", ecran_l);
        return 1;
    }
    region_g = sys6(BO_SHM_CREATE, (u64)ecran_l * ecran_h * 4u, 0, 0, 0, 0, 0);
    exige(region_g > 0, "bureau : image de l'ecran creee");
    if (region_g <= 0) return 1;
    {
        /* Lecture + ecriture : le curseur se compose sur ce qui est deja la. */
        i64 a = sys6(BO_SHM_MAP, (u64)region_g, 3, 0, 0, 0, 0);
        if (a > 0) ecran_px = (u32 *)a;
        ecris_nombre("[COMPOSITED] projection_ecran=", ecran_px ? 1 : 0);
    }
    struct rect tout = { 0, 0, ecran_l, ecran_h };
    if (dock) {
        /* Un bureau utilisable : dock, curseur et cases visibles d'emblee. */
        interactif = 1;
        cur_x = ecran_l / 2; cur_y = ecran_h / 2; cur_visible = 1;
        ecris_nombre("COMPOSITED_DOCK_PRET applications=", nfen);
        for (int k = 0; k < nfen; k++) ecris_ligne("COMPOSITED_DOCK_APP nom=", noms[k]);
    }
    exige(recompose(tout) >= 0, "bureau : fond presente");

    i64 attente = sys6(BO_WAITSET_CREATE, 0, 0, 0, 0, 0, 0);
    attente_g = attente;
    int ajoutees = 0, attendues = 0;
    for (int i = 0; i < nfen; i++) {
        if (!fens[i].poignee) { fens[i].vivante = 0; continue; }   /* differee : au dock */
        fens[i].vivante = 1; attendues++;
        if (attente > 0 && sys6(BO_WAITSET_ADD, (u64)attente, (u64)fens[i].poignee, (u64)i + 1, 0, 0, 0) == 0) ajoutees++;
    }
    exige(ajoutees == attendues, "bureau : chaque fenetre attendue dans un waitset");
    /* BOUCHAUD_ENTREES_RING3_V1 : la capacite d'affichage est lisible quand
     * une entree attend ; le bureau dort entre deux gestes. */
    if (attente > 0 && sys6(BO_WAITSET_ADD, (u64)attente, (u64)affichage, 100, 0, 0, 0) == 0)
        ecris("COMPOSITED_ENTREES_ATTENDUES\n");
    else
        ecris("COMPOSITED_ENTREES_SANS_REVEIL\n");
    ecris_nombre("COMPOSITED_BUREAU_PRET fenetres=", nfen);
    ecris_nombre("[COMPOSITED] ecran_l=", ecran_l);
    ecris_nombre("[COMPOSITED] ecran_h=", ecran_h);

    struct bo_wait_event evenements[FEN_MAX + 1];
    u64 premiere = 0, debut_ns = 0;
    int refus_eprouves = 0, etape = 0;
    vivantes = attendues;
    u32 etat[10];
    while (vivantes > 0 || dock) {
        i64 n = sys6(BO_WAITSET_WAIT, (u64)attente, (u64)evenements, FEN_MAX + 1, 1000000000UL, 0, 0);
        if (n < 0 && n != -BO_E_TIMED_OUT) { ecris_nombre("COMPOSITED_BUREAU_FAIL attente=", n); return 1; }
        traite_entrees();
        for (int i = 0; i < nfen; i++) {
            struct fen *f = &fens[i];
            if (!f->vivante) continue;
            i64 v = sys6(BO_FENETRE_POMPE, (u64)f->poignee, (u64)etat, 0, 0, 0, 0);
            if (v < 0) { ecris_nombre("COMPOSITED_BUREAU_FAIL pompe=", v); return 1; }
            f->pid = etat[1];
            /* Revue #298 : une trame n'est comptee que si le client en a
             * LIVRE une nouvelle (compte du noyau, etat[8]). Un reveil du
             * waitset cause par un autre client ne fait plus avancer le
             * compte d'une fenetre figee. */
            u32 nouvelles = etat[8] - f->livrees;
            f->livrees = etat[8];
            if (v == 0) {
                /* Mort : la fenetre disparait, les autres continuent. */
                f->vivante = 0; vivantes--;
                ecris_nombre("COMPOSITED_BUREAU_CLIENT_MORT pid=", f->pid);
                sys6(BO_WAITSET_REMOVE, (u64)attente, (u64)i + 1, 0, 0, 0, 0);
                sys6(BO_HANDLE_CLOSE, (u64)f->poignee, 0, 0, 0, 0, 0);
                if (f->visible) {
                    f->visible = 0;
                    exige(recompose(cadre_de(f)) >= 0, "bureau : fenetre du client mort effacee");
                    recompose_barre(active());   /* la fenetre qui devient active */
                }
                if (dock) recompose(rect_dock());
                continue;
            }
            u32 dx = etat[4], dy = etat[5], dl = etat[6], dh = etat[7];
            if (!f->visible) {
                /* Minimisee : ses trames sont pompees (le client avance), pas dessinees. */
                if (f->minimisee) { if (nouvelles) { f->trames++; trames_total++; } continue; }
                if (etat[2] == 0 || etat[3] == 0) continue;
                f->l = etat[2]; f->h = etat[3];
                place(i);
                int avant = active();
                f->visible = 1;
                publie_fenetre(i, "COMPOSITED_BUREAU_FENETRE indice=");
                recompose(cadre_de(f));
                if (avant >= 0 && avant != active()) recompose_barre(avant);   /* elle cesse d'etre active */
                if (dock) {
                    /* Ouverte depuis le dock : elle a le foyer, l'autre le perd. */
                    if (active() == i && avant != i) foyer(avant, i);
                    recompose(rect_dock());
                }
                dl = 0;
            } else if (etat[2] != f->l || etat[3] != f->h) {
                /* Taille peinte changee : tout le cadre, ancien et nouveau. */
                struct rect avant = cadre_de(f);
                f->l = etat[2]; f->h = etat[3];
                recompose(avant); recompose(cadre_de(f));
                publie_fenetre(i, "COMPOSITED_BUREAU_FENETRE indice=");
                dl = 0;
            }
            if (dl && dh) {
                if (dx + dl > f->l) dl = dx < f->l ? f->l - dx : 0;
                if (dy + dh > f->h) dh = dy < f->h ? f->h - dy : 0;
            }
            /* Revue #298 : le dommage est coupe a l'ecran, comme dans
             * `recompose` : une fenetre plus large que l'ecran ne fait plus
             * demander au noyau une lecture ou une presentation hors bornes
             * (refusees, contenu visible perime). */
            struct rect d = { f->x + dx, f->y + dy, dl, dh }, ecran = { 0, 0, ecran_l, ecran_h };
            if (dl && dh && !intersecte(d, ecran, &d)) dl = 0;
            if (dl && dh) {
                if (recouverte(i, d)) {
                    recompose(d);
                } else {
                    if (recopie_contenu(f, d) < 0) continue;
                    superpose_curseur(d);
                    if (presente_rect(d) < 0) continue;
                }
            }
            if (!nouvelles) continue;
            f->trames++; trames_total++;
            if (!premiere) {
                premiere = 1; debut_ns = maintenant_ns();
                ecris_nombre("COMPOSITED_BUREAU_PREMIERE_TRAME fenetre=", i);
            }
            if (!refus_eprouves && f->trames >= 3) {
                refus_eprouves = 1;
                eprouve_refus(f->poignee, f->l, f->h, f->x, f->y);
            }
            if (trames_total % 120 == 0) {
                ecris_nombre("COMPOSITED_BUREAU_MESURE trames=", (i64)trames_total);
                ecris_nombre("[COMPOSITED] pixels_copies=", (i64)pixels_total);
                ecris_nombre("[COMPOSITED] lit_us_moy=", (i64)(lit_ns / trames_total / 1000));
                ecris_nombre("[COMPOSITED] lit_us_max=", (i64)(lit_max / 1000));
                ecris_nombre("[COMPOSITED] presente_us_moy=", (i64)(pres_ns / trames_total / 1000));
                ecris_nombre("[COMPOSITED] presente_us_max=", (i64)(pres_max / 1000));
                ecris_nombre("[COMPOSITED] recompositions=", (i64)recompositions);
                ecris_nombre("[COMPOSITED] duree_ms=", (i64)((maintenant_ns() - debut_ns) / 1000000));
                for (int k = 0; k < nfen; k++) publie_trames(k);
            }
        }
        /* Scenario : la fenetre du fond glisse, puis monte au premier plan. */
        if (scenario && etape < 21 && nfen >= 2 && fens[0].visible && fens[1].visible
            && fens[0].trames >= 240 && fens[1].trames >= 240) {
            if (etape == 0) ecris("COMPOSITED_BUREAU_SCENARIO debut deplacement\n");
            if (etape < 20) {
                deplace(0, fens[0].x + 8, fens[0].y + 4);
            } else {
                remonte(0);
                /* TOUTES les fenetres visibles : `remonte` decale le rang de
                 * chacune. Ne republier que 0 et 1 laissait a une troisieme
                 * (la mire du banc applications) un rang perime, egal a celui
                 * de la fenetre remontee -- et le juge l'empilait au-dessus. */
                for (int k = 0; k < nfen; k++)
                    if (fens[k].visible) publie_fenetre(k, "COMPOSITED_BUREAU_SCENARIO_FIN fenetre=");
                ecris("COMPOSITED_BUREAU_SCENARIO_PILE_PUBLIEE\n");
            }
            etape++;
        }
        /* Scenario complet : une etape toutes les 4 s -- le banc capture
         * l'ecran entre deux etapes, et chaque capture doit tomber DANS son
         * etape (une cadence en trames les rapprochait a 1 s sous TCG). */
        if (scenario == 2 && etape >= 21 && etape < 27) {
            u64 maintenant = maintenant_ns();
            if (attente_etape == 0) attente_etape = maintenant + 4000000000UL;
            if (maintenant >= attente_etape) {
                attente_etape = 0;
                if (etape == 21) {
                    i64 z = sys6(BO_FENETRE_CONFIGURE, (u64)fens[1].poignee, 480, 300, 1, 0, 0);
                    exige(z == (((i64)480 << 32) | 300), "bureau : redimensionnement 480x300 accepte");
                    i64 trop = sys6(BO_FENETRE_CONFIGURE, (u64)fens[1].poignee, 0, 300, 1, 0, 0);
                    exige(trop == -BO_E_INVALID_ARGUMENT, "bureau : zone vide refusee");
                    ecris("COMPOSITED_BUREAU_ETAPE redimension fenetre=1\n");
                } else if (etape == 22) {
                    minimise(0);
                } else if (etape == 23) {
                    restaure(0);
                } else if (etape == 24) {
                    exige(sys6(BO_FENETRE_FERME, (u64)fens[1].poignee, 0, 0, 0, 0, 0) == 0,
                          "bureau : fermeture demandee");
                    ecris("COMPOSITED_BUREAU_ETAPE fermeture fenetre=1\n");
                } else if (etape == 25) {
                    if (fens[1].vivante) { attente_etape = maintenant; continue; }  /* attendre la sortie */
                    i64 h = sys6(BO_DISPLAY_RELANCE_CLIENT, (u64)affichage_g, 1, 0, 0, 0, 0);
                    exige(h > 0, "bureau : application relancee");
                    i64 hors = sys6(BO_DISPLAY_RELANCE_CLIENT, (u64)affichage_g, 7, 0, 0, 0, 0);
                    exige(hors < 0, "bureau : relance hors configuration refusee");
                    if (h > 0) {
                        struct fen *f = &fens[1];
                        /* Le pid du NOUVEAU client n'est connu qu'au prochain
                         * pompage : jusque-la, 0. Garder l'ancien attribuait
                         * le compteur remis a zero au client mort -- un releve
                         * tombe entre les deux publiait `pid=<ancien>
                         * trames=0` (bureau ring 3, main@35aa30e, run 43415280000). */
                        f->poignee = h; f->pid = 0; f->vivante = 1; f->visible = 0; f->minimisee = 0; f->trames = 0; f->livrees = 0;
                        sys6(BO_WAITSET_ADD, (u64)attente, (u64)h, 2, 0, 0, 0);
                        vivantes++;
                        ecris("COMPOSITED_BUREAU_ETAPE relance fenetre=1\n");
                    }
                } else if (etape == 26) {
                    ecris(echecs == 0 ? "COMPOSITED_BUREAU_SCENARIO_COMPLET\n" : "COMPOSITED_BUREAU_SCENARIO_ECHEC\n");
                }
                etape++;
            }
        }
    }

    ecris_nombre("COMPOSITED_BUREAU_BILAN trames=", (i64)trames_total);
    ecris_nombre("[COMPOSITED] entrees_routees=", (i64)entrees_routees);
    ecris_nombre("[COMPOSITED] appels_region=", (i64)appels_region);
    ecris_nombre("[COMPOSITED] entrees_refusees=", (i64)entrees_refusees);
    ecris_nombre("[COMPOSITED] touches_routees=", (i64)touches_routees);
    for (int k = 0; k < nfen; k++) publie_trames(k);
    if (trames_total) {
        ecris_nombre("[COMPOSITED] lit_us_moy=", (i64)(lit_ns / trames_total / 1000));
        ecris_nombre("[COMPOSITED] presente_us_moy=", (i64)(pres_ns / trames_total / 1000));
    }
    ecris(echecs == 0 && trames_total > 0 ? "COMPOSITED_BUREAU_OK\n" : "COMPOSITED_BUREAU_FAIL\n");
    /* Le bureau reste affiche : le service vit, sans plus rien a composer. */
    for (;;) {
        sys6(BO_WAITSET_WAIT, (u64)attente, (u64)evenements, FEN_MAX + 1, 1000000000UL, 0, 0);
        traite_entrees();   /* le curseur vit encore sur le bureau vide */
    }
    return 0;
}

/* L'ENTREE D'UN PROCESSUS N'EST PAS UN APPEL DE FONCTION.
 *
 * Le noyau SAUTE ici avec une pile alignee sur seize octets. Une fonction C,
 * elle, est compilee en supposant qu'un `call` vient d'empiler une adresse de
 * retour -- donc que `rsp` vaut huit modulo seize a son entree. Ecrire `_start`
 * en C ordinaire decale ainsi TOUT le reste de huit octets.
 *
 * Le decalage ne se voit nulle part jusqu'a la premiere instruction qui exige
 * vraiment l'alignement. Ici, c'etait un `movaps %xmm0,0x60(%rsp)` emis par le
 * compilateur pour initialiser une structure locale :
 *
 *     faute de protection generale en ring 3 : rip=0x4000004012b7
 *                                              rsp=0x5ffbfffff5b8
 *
 * 0x5b8 + 0x60 = 0x618, soit huit modulo seize. `movaps` sur une adresse non
 * alignee leve un #GP, et le processus mourait apres trois etapes reussies.
 *
 * `native-ipc-ring3-probe` avait deja ce motif, et pour cette raison. On le
 * reprend a l'identique : realigner explicitement, puis appeler.
 */
void _start(void)
{
    __asm__ volatile(
        "movq %rsp, %rdi\n\t"
        "andq $-16, %rsp\n\t"
        "call demarre\n\t"
        "ud2\n\t"
    );
}

/* Appelee par `_start` avec une pile conforme a l'ABI. */
void demarre(u64 *pile);
void demarre(u64 *pile)
{
    i64 affichage = capacite_affichage(pile);
    int code;
    if (affichage >= 0 && (lit_fenetres(pile) > 0 || variable_texte(pile, "BO_BUREAU_DOCK=1"))) {
        /* `/bin/composited bureau` : de vraies applications, d'autres processus. */
        nfen = 0;
        code = bureau(affichage, pile);
    } else if (affichage >= 0) {
        /* `/bin/composited presentation`, lance par le noyau. */
        code = presentation(affichage);
    } else {
        code = principal();
        if (presentation(-1) != 0) code = 1;
    }
    sys6(231, (u64)code, 0, 0, 0, 0, 0); /* exit_group */
    __builtin_unreachable();
}
