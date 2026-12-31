/*
 * Bouchaud native ABI -- the ONE C description of the kernel contract.
 *
 * Mirror of src/kernel/native/abi/{types,numbers,wire}.rs. Any change here
 * must be made there too; tools/ci/verifie_sdk_abi.py compares both sides and
 * fails the build on divergence.
 *
 * Freestanding: no libc type, no libc header.
 */
#ifndef BOUCHAUD_ABI_H
#define BOUCHAUD_ABI_H

typedef unsigned long      bo_u64;
typedef unsigned int       bo_u32;
typedef unsigned short     bo_u16;
typedef unsigned char      bo_u8;
typedef long               bo_i64;
typedef int                bo_i32;
typedef unsigned long      bo_usize;

/* ABI version: major << 16 | minor. */
#define BO_ABI_MAJOR 1
#define BO_ABI_MINOR 16

#define BO_NATIVE_BASE            0x424f0000UL
#define BO_NR_VERSION             (BO_NATIVE_BASE + 0x00)
#define BO_NR_HANDLE_CLOSE        (BO_NATIVE_BASE + 0x01)
#define BO_NR_HANDLE_DUP          (BO_NATIVE_BASE + 0x02)
#define BO_NR_HANDLE_INFO         (BO_NATIVE_BASE + 0x03)
#define BO_NR_HANDLE_COUNT        (BO_NATIVE_BASE + 0x04)
#define BO_NR_CHANNEL_CREATE      (BO_NATIVE_BASE + 0x10)
#define BO_NR_CHANNEL_SEND        (BO_NATIVE_BASE + 0x11)
#define BO_NR_CHANNEL_RECV        (BO_NATIVE_BASE + 0x12)
#define BO_NR_CHANNEL_SEND_ATTENUE (BO_NATIVE_BASE + 0x13)
#define BO_NR_EVENT_CREATE        (BO_NATIVE_BASE + 0x20)
#define BO_NR_EVENT_SIGNAL        (BO_NATIVE_BASE + 0x21)
#define BO_NR_EVENT_RESET         (BO_NATIVE_BASE + 0x22)
#define BO_NR_EVENT_QUERY         (BO_NATIVE_BASE + 0x23)
#define BO_NR_WAITSET_CREATE      (BO_NATIVE_BASE + 0x30)
#define BO_NR_WAITSET_ADD         (BO_NATIVE_BASE + 0x31)
#define BO_NR_WAITSET_REMOVE      (BO_NATIVE_BASE + 0x32)
#define BO_NR_WAITSET_POLL        (BO_NATIVE_BASE + 0x33)
#define BO_NR_WAITSET_WAIT        (BO_NATIVE_BASE + 0x34)
#define BO_NR_SHM_CREATE          (BO_NATIVE_BASE + 0x40)
#define BO_NR_SHM_SIZE            (BO_NATIVE_BASE + 0x41)
#define BO_NR_SHM_READ            (BO_NATIVE_BASE + 0x42)
#define BO_NR_SHM_WRITE           (BO_NATIVE_BASE + 0x43)
#define BO_NR_SHM_FILL_RECT       (BO_NATIVE_BASE + 0x44)
/* ABI 1.7 (BOUCHAUD_SHM_PROJECTION_V1) : projection sans copie d'une region. */
#define BO_NR_SHM_MAP             (BO_NATIVE_BASE + 0x45)
#define BO_NR_SHM_UNMAP           (BO_NATIVE_BASE + 0x46)
#define BO_SHM_PROT_READ          1u
#define BO_SHM_PROT_WRITE         2u
#define BO_NR_PROCESS_SPAWN       (BO_NATIVE_BASE + 0x50)
#define BO_NR_PROCESS_INFO        (BO_NATIVE_BASE + 0x51)
#define BO_NR_PROCESS_KILL        (BO_NATIVE_BASE + 0x52)
#define BO_NR_TIME_NOW            (BO_NATIVE_BASE + 0x60)
#define BO_NR_UPDATE_STATE        (BO_NATIVE_BASE + 0x70)
#define BO_NR_UPDATE_COMMIT_HEALTH (BO_NATIVE_BASE + 0x71)
#define BO_NR_UPDATE_INSTALL_BEGIN (BO_NATIVE_BASE + 0x72)
#define BO_NR_UPDATE_INSTALL_WRITE (BO_NATIVE_BASE + 0x73)
#define BO_NR_UPDATE_INSTALL_FINISH (BO_NATIVE_BASE + 0x74)
#define BO_NR_UPDATE_INSTALL_VERIFY (BO_NATIVE_BASE + 0x75)
#define BO_NR_DISPLAY_PRESENT     (BO_NATIVE_BASE + 0x80)
/* ABI 1.4 (BOUCHAUD_BUREAU_RING3_2A) : taille de l'ecran ; fenetre d'une
 * application confiee au compositeur (pomper/valider, recopier un rectangle). */
#define BO_NR_DISPLAY_INFO        (BO_NATIVE_BASE + 0x81)
#define BO_NR_FENETRE_POMPE       (BO_NATIVE_BASE + 0x90)
#define BO_NR_FENETRE_LIT         (BO_NATIVE_BASE + 0x91)
#define BO_NR_FENETRE_CONFIGURE   (BO_NATIVE_BASE + 0x92)
#define BO_NR_FENETRE_FERME       (BO_NATIVE_BASE + 0x93)
#define BO_NR_DISPLAY_RELANCE_CLIENT (BO_NATIVE_BASE + 0x82)
#define BO_NR_DISPLAY_ENTREES     (BO_NATIVE_BASE + 0x83)
#define BO_NR_FENETRE_ENTREE      (BO_NATIVE_BASE + 0x94)
#define BO_NR_GRAPHICS_STATE      (BO_NATIVE_BASE + 0xa0)
#define BO_NR_GRAPHICS_ORDER      (BO_NATIVE_BASE + 0xa1)
#define BO_NR_GRAPHICS_LOADS      (BO_NATIVE_BASE + 0xa2)
/* ABI 1.10 (BOUCHAUD_API_NATIVE_V1) : reserves aux programmes qui portent un
 * manifeste ; en Rust, `userland/libs/bo`. */
#define BO_NR_ACCES_OBTIENT       (BO_NATIVE_BASE + 0xb0)
#define BO_NR_ACCES_CHOISIT       (BO_NATIVE_BASE + 0xba)
#define BO_NR_CANAL_CHOISIT       (BO_NATIVE_BASE + 0xbb)
#define BO_NR_DOSSIER_OUVRE       (BO_NATIVE_BASE + 0xb1)
#define BO_NR_DOSSIER_LISTE       (BO_NATIVE_BASE + 0xb2)
#define BO_NR_DOSSIER_RETIRE      (BO_NATIVE_BASE + 0xb3)
#define BO_NR_DOSSIER_REMPLACE    (BO_NATIVE_BASE + 0xb4)
#define BO_NR_FICHIER_LIT         (BO_NATIVE_BASE + 0xb5)
#define BO_NR_FICHIER_ECRIT       (BO_NATIVE_BASE + 0xb6)
#define BO_NR_FICHIER_TAILLE      (BO_NATIVE_BASE + 0xb7)
#define BO_NR_FICHIER_RETAILLE    (BO_NATIVE_BASE + 0xb8)
#define BO_NR_FICHIER_DURABLE     (BO_NATIVE_BASE + 0xb9)
#define BO_NR_RESEAU_CONNECTE     (BO_NATIVE_BASE + 0xc0)
#define BO_NR_FLUX_LIT            (BO_NATIVE_BASE + 0xc1)
#define BO_NR_FLUX_ECRIT          (BO_NATIVE_BASE + 0xc2)
#define BO_NR_SERVICE_ACCUEILLE   (BO_NATIVE_BASE + 0xc3)
#define BO_NR_SERVICE_ADRESSE     (BO_NATIVE_BASE + 0xc4)
#define BO_NR_SON_JOUE            (BO_NATIVE_BASE + 0xc5)
#define BO_NR_SON_RESTE           (BO_NATIVE_BASE + 0xc6)
/* Reserve a /bin/bureau : le noyau refuse les autres programmes. */
#define BO_NR_BUREAU             (BO_NATIVE_BASE + 0xc7)

/* Errors are returned as negative values: -BO_E_xxx. */
#define BO_E_INVALID_CALL      1
#define BO_E_INVALID_ARGUMENT  2
#define BO_E_BAD_HANDLE        3
#define BO_E_WRONG_TYPE        4
#define BO_E_ACCESS_DENIED     5
#define BO_E_WOULD_BLOCK       6
#define BO_E_BUFFER_TOO_SMALL  7
#define BO_E_QUEUE_FULL        8
#define BO_E_PEER_CLOSED       9
#define BO_E_NO_SPACE          10
#define BO_E_FAULT             11
#define BO_E_TOO_LARGE         12
#define BO_E_NOT_FOUND         13
#define BO_E_TIMED_OUT         14
#define BO_E_DEVICE            15
#define BO_E_ALREADY_EXISTS    16
#define BO_E_NOT_EMPTY         17
#define BO_E_CANCELLED         18

/* Object kinds (bo_handle_info.kind). */
#define BO_KIND_CHANNEL        1
#define BO_KIND_EVENT          2
#define BO_KIND_WAITSET        3
#define BO_KIND_SHARED_REGION  4
#define BO_KIND_PROCESS        5
#define BO_KIND_UPDATE         6
#define BO_KIND_DISPLAY        7
#define BO_KIND_FENETRE        8
#define BO_KIND_GRAPHISMES     9
#define BO_KIND_DOSSIER        10
#define BO_KIND_FICHIER        11
#define BO_KIND_RESEAU         12
#define BO_KIND_FLUX           13
#define BO_KIND_SERVICE        14
#define BO_KIND_SON            15

/* Rights. */
#define BO_RIGHT_READ          (1u << 0)
#define BO_RIGHT_WRITE         (1u << 1)
#define BO_RIGHT_SIGNAL        (1u << 2)
#define BO_RIGHT_MAP           (1u << 3)
#define BO_RIGHT_DUP           (1u << 4)
#define BO_RIGHT_TRANSFER      (1u << 5)
#define BO_RIGHT_INSPECT       (1u << 6)
#define BO_RIGHT_WAIT          (1u << 7)
#define BO_RIGHT_UPDATE_HEALTH (1u << 8)
#define BO_RIGHT_UPDATE_INSTALL (1u << 9)
#define BO_RIGHT_DISPLAY_PRESENT (1u << 10)
#define BO_RIGHT_GRAPHICS_CONTROL (1u << 11)
#define BO_RIGHTS_ALL          0xfffu

/* Signals. */
#define BO_SIGNAL_READABLE     (1u << 0)
#define BO_SIGNAL_WRITABLE     (1u << 1)
#define BO_SIGNAL_SIGNALED     (1u << 2)
#define BO_SIGNAL_PEER_CLOSED  (1u << 3)
#define BO_SIGNAL_TERMINATED   (1u << 4)

/* Limits. */
#define BO_MAX_MESSAGE_BYTES   (256 * 1024)
#define BO_MAX_MESSAGE_HANDLES 16
#define BO_MAX_SPAWN_HANDLES   8
#define BO_MAX_SPAWN_PATH      255

/* Process states (bo_process_info.state). */
#define BO_PROCESS_RUNNING     1
#define BO_PROCESS_TERMINATED  2

struct bo_recv_meta     { bo_u64 bytes; bo_u64 handles; };
struct bo_handle_info   { bo_u32 kind; bo_u32 rights; bo_u32 signals; bo_u32 reserved; };
struct bo_wait_event    { bo_u64 key; bo_u32 signals; bo_u32 reserved; };
struct bo_spawn_result  { bo_u64 pid; bo_u64 process; };
struct bo_process_info  { bo_u64 pid; bo_u32 state; bo_i32 exit_code; };
/* bo_update_state (ABI 1.2). Slots 0 = A, 1 = B; states 0 empty, 1 candidate,
 * 2 good, 3 bad; boot_reason as in system/update-core/src/passage.rs. */
struct bo_update_state  { bo_u32 booted_slot; bo_u32 boot_reason; bo_u32 attempts_left;
                          bo_u32 active_slot; bo_u32 state_a; bo_u32 state_b;
                          bo_u64 meta_sequence; bo_u64 boot_id; };

/* bo_graphics_state / bo_graphics_load (ABI 1.9). Counters are cumulative. */
struct bo_graphics_state { bo_u32 flags; bo_u32 measured_mhz; bo_u64 frames; bo_u64 missed;
                           bo_u64 gpu_faults; bo_u64 orders; bo_u64 build; };
#define BO_GFX_NATIVE_AVAILABLE (1u << 0)  /* the monitor attests 1080p100 */
#define BO_GFX_NATIVE_ACTIVE    (1u << 1)
#define BO_GFX_UNCONFIRMED      (1u << 2)  /* returns by itself unless confirmed */
#define BO_GFX_FLIP_READY       (1u << 3)
#define BO_GFX_FLIP_ACTIVE      (1u << 4)
#define BO_GFX_FLIP_FAULT       (1u << 5)
#define BO_GFX_GPU_COPIES       (1u << 6)
#define BO_GFX_UNDERFLOW        (1u << 7)  /* sticky until BO_GFX_CLEAR */
#define BO_GFX_PERSIST_READY    (1u << 8)  /* /persist faithfully mounted: a mark read there is true */
#define BO_GFX_ENGINE_BUSY      (1u << 9)  /* the 3D engine is being opened */
struct bo_graphics_load  { bo_u32 pid; bo_u32 parent; bo_u32 flags; bo_u32 threads;
                           bo_u64 cpu_ns; bo_u64 switches; bo_u64 burst_ns; };
#define BO_GFX_LOAD_WINDOW      (1u << 0)  /* root process of an open window */
#define BO_GFX_LOAD_FOCUS       (1u << 1)
#define BO_GFX_LOAD_INTERACTIVE (1u << 2)
/* Orders: bo_graphics_order(cap, order, a, b). */
#define BO_GFX_GPU_STEP  1   /* a = 1..5 bring-up steps, 6 = back to the CPU */
#define BO_GFX_FLIP      2   /* a = 0/1 */
#define BO_GFX_NATIVE    3   /* a = seconds before the automatic return */
#define BO_GFX_CONFIRM   4
#define BO_GFX_FIRMWARE  5   /* back to the firmware mode */
#define BO_GFX_CLEAR     6   /* clear the underflow witnesses */
#define BO_GFX_CLASS     7   /* a = pid of a window family, b = 1 graphics, 0 compute */
#define BO_GFX_SHOW      8   /* the screen is settled: the desktop may appear; a = 1: the 3D engine
                                follows, the desktop may wait for a moving wallpaper */
#define BO_GFX_ENGINE    9   /* a = 0: open the 3D engine to applications (asynchronous) */

#endif
