use bootloader::{BootConfig, UefiBoot};
use std::env;
use std::error::Error;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek};
use std::path::{Path, PathBuf};

const MIB: u64 = 1024 * 1024;
const FAT_MIN_HEADROOM: u64 = 64 * MIB;
const SLOT_MARGE_ALERTE: u64 = 10 * MIB;
const BLACKBOX_PARTITION_BYTES: u64 = 32 * MIB; // BOUCHAUD_TRIGKEY_BLACKBOX_V1

fn round_up_mib(value: u64) -> u64 { ((value + MIB - 1) / MIB) * MIB }

fn copy_into_fat(dir: &fatfs::Dir<&File>, target: &str, source: &Path) -> Result<u64, Box<dyn Error>> {
    let mut input = File::open(source)?;
    let mut output = dir.create_file(target)?;
    output.truncate()?;
    Ok(io::copy(&mut input, &mut output)?)
}

fn create_large_uefi_fat(
    tftp: &Path,
    ramdisk: &Path,
    preboot_shim: Option<&Path>,
    out_fat: &Path,
) -> Result<(u64, u64), Box<dyn Error>> {
    let bootloader = tftp.join("bootloader");
    let kernel = tftp.join("kernel-x86_64");
    let config = tftp.join("boot.json");
    for path in [&bootloader, &kernel, &config, ramdisk] {
        if !path.is_file() { return Err(format!("source UEFI/FAT absente: {}", path.display()).into()); }
    }
    if let Some(shim) = preboot_shim {
        if !shim.is_file() { return Err(format!("preboot shim absent: {}", shim.display()).into()); }
    }

    let mut needed = fs::metadata(&bootloader)?.len()
        + fs::metadata(&kernel)?.len()
        + fs::metadata(&config)?.len()
        + fs::metadata(ramdisk)?.len();
    if let Some(shim) = preboot_shim { needed = needed.saturating_add(fs::metadata(shim)?.len()); }

    let proportional = (needed + 31) / 32;
    let headroom = FAT_MIN_HEADROOM.max(proportional);
    let fat_size = round_up_mib(needed.checked_add(headroom).ok_or("taille FAT overflow")?);

    let fat_file = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(out_fat)?;
    fat_file.set_len(fat_size)?;
    let options = fatfs::FormatVolumeOptions::new()
        .fat_type(fatfs::FatType::Fat32)
        .bytes_per_cluster(4096)
        .volume_label(*b"BOUCHAUDOS!");
    fatfs::format_volume(&fat_file, options)?;
    let filesystem = fatfs::FileSystem::new(&fat_file, fatfs::FsOptions::new())?;

    {
        let root = filesystem.root_dir();
        let efi = root.create_dir("efi")?;
        let boot = efi.create_dir("boot")?;
        let mut copied = 0u64;
        if let Some(shim) = preboot_shim {
            copied += copy_into_fat(&boot, "bootx64.efi", shim)?;
            copied += copy_into_fat(&boot, "bouchaud-loader.efi", &bootloader)?;
        } else {
            copied += copy_into_fat(&boot, "bootx64.efi", &bootloader)?;
        }
        copied += copy_into_fat(&root, "kernel-x86_64", &kernel)?;
        copied += copy_into_fat(&root, "boot.json", &config)?;
        copied += copy_into_fat(&root, "ramdisk", ramdisk)?;
        if copied != needed {
            return Err(format!("copie FAT incomplete: copied={} expected={}", copied, needed).into());
        }
    }
    filesystem.unmount()?;
    Ok((fat_size, headroom))
}

fn create_gpt_disk(fat_image: &Path, output: &Path) -> Result<(), Box<dyn Error>> {
    let mut disk = OpenOptions::new().create(true).truncate(true).read(true).write(true).open(output)?;
    let partition_size = fs::metadata(fat_image)?.len();
    let disk_size = partition_size
        .checked_add(BLACKBOX_PARTITION_BYTES)
        .and_then(|v| v.checked_add(1024 * 128))
        .ok_or("taille GPT/BLACKBOX overflow")?;
    disk.set_len(disk_size)?;
    let mbr = gpt::mbr::ProtectiveMBR::with_lb_size(u32::try_from((disk_size / 512) - 1).unwrap_or(0xFF_FF_FF_FF));
    mbr.overwrite_lba0(&mut disk)?;
    let block_size = gpt::disk::LogicalBlockSize::Lb512;
    let mut table = gpt::GptConfig::new().writable(true).initialized(false).logical_block_size(block_size).create_from_device(Box::new(&mut disk), None)?;
    table.update_partitions(Default::default())?;
    let id = table.add_partition("boot", partition_size, gpt::partition_types::EFI, 0, None)?;
    let blackbox_id = table.add_partition(
        "BOUCHAUD-BLACKBOX",
        BLACKBOX_PARTITION_BYTES,
        gpt::partition_types::LINUX_FS,
        0,
        None,
    )?;
    let partition = table.partitions().get(&id).ok_or_else(|| io::Error::new(io::ErrorKind::Other, "partition EFI absente apres creation"))?;
    let start = partition.bytes_start(block_size).map_err(|e| io::Error::new(io::ErrorKind::Other, format!("offset partition EFI invalide: {e:?}")))?;
    let blackbox = table.partitions().get(&blackbox_id).ok_or_else(|| io::Error::new(io::ErrorKind::Other, "partition BLACKBOX absente apres creation"))?;
    println!(
        "BOUCHAUD_BLACKBOX_PARTITION first_lba={} last_lba={} bytes={}",
        blackbox.first_lba,
        blackbox.last_lba,
        (blackbox.last_lba - blackbox.first_lba + 1) * 512,
    );
    table.write()?;
    disk.seek(io::SeekFrom::Start(start))?;
    io::copy(&mut File::open(fat_image)?, &mut disk)?;
    Ok(())
}

fn create_large_ramdisk_image(image: &UefiBoot, ramdisk: &Path, preboot_shim: Option<&Path>, output: &Path) -> Result<(), Box<dyn Error>> {
    let parent = output.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let temp = tempfile::tempdir_in(parent)?;
    let tftp = temp.path().join("tftp");
    fs::create_dir_all(&tftp)?;
    image.create_pxe_tftp_folder(&tftp)?;
    let fat = temp.path().join("boot-fat-large.img");
    let (fat_size, headroom) = create_large_uefi_fat(&tftp, ramdisk, preboot_shim, &fat)?;
    println!("BOUCHAUD_UEFI_FAT_HEADROOM fat_bytes={} headroom_bytes={}", fat_size, headroom);
    create_gpt_disk(&fat, output)?;
    Ok(())
}

/// Depose, dans un dossier, les fichiers que l'ESP d'une machine INSTALLEE
/// doit porter -- sous les noms exacts que l'installateur du noyau cherche.
///
/// # Pourquoi cette correspondance est decidee ici
///
/// `bootx64.efi` n'est pas toujours le meme fichier : c'est le shim de preboot
/// quand il y en a un, et le chargeur sinon. Ecrire cette regle a deux
/// endroits -- ici pour la cle, ailleurs pour l'installation -- garantit qu'un
/// jour les deux divergeront, et la machine installee demarrera sur autre
/// chose que la cle. Un seul endroit la connait donc, et l'installation
/// recopie ce que ce dossier contient.
/// La configuration d'amorcage, decidee EN UN SEUL ENDROIT.
///
/// L'image de la cle et la charge d'installation doivent porter le meme
/// `boot.json`. Deux constructions separees de cette configuration finiraient
/// par diverger, et la machine installee demarrerait avec des reglages que
/// personne n'a choisis -- un mode video different, par exemple, sur une
/// machine ou l'on ne peut plus rien lire pour s'en apercevoir.
fn configuration(min: Option<(u64, u64)>, avec_shim: bool) -> BootConfig {
    let mut config = BootConfig::default();
    config.serial_logging = false;
    config.frame_buffer_logging = false; // diagnostics remain in kernel serial/blackbox
    // BOUCHAUD_DIAG_JALONS_V1 : image de diagnostic seulement -- le chargeur
    // nomme ses propres etapes a l'ecran (lecture du noyau et du ramdisk,
    // sortie des services UEFI, saut vers le noyau).
    if env::var("BO_DIAG_JALONS").as_deref() == Ok("1") {
        config.frame_buffer_logging = true;
    }
    if let Some((width, height)) = min {
        if width != 0 && height != 0 && !avec_shim {
            config.frame_buffer.minimum_framebuffer_width = Some(width as _);
            config.frame_buffer.minimum_framebuffer_height = Some(height as _);
        }
    }
    config
}

fn emet_charge_installation(
    kernel: &Path,
    shim: Option<&Path>,
    min: Option<(u64, u64)>,
    sortie: &Path,
) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(sortie)?;
    let temp = tempfile::tempdir()?;
    let tftp = temp.path().join("tftp");
    fs::create_dir_all(&tftp)?;
    let mut image = UefiBoot::new(kernel);
    image.set_boot_config(&configuration(min, shim.is_some()));
    image.create_pxe_tftp_folder(&tftp)?;

    let bootloader = tftp.join("bootloader");
    let noyau = tftp.join("kernel-x86_64");
    let config = tftp.join("boot.json");
    for chemin in [&bootloader, &noyau, &config] {
        if !chemin.is_file() {
            return Err(format!("source absente: {}", chemin.display()).into());
        }
    }

    // La MEME regle que `create_large_uefi_fat` : le shim prend la place de
    // `bootx64.efi`, et le chargeur devient le second etage.
    match shim {
        Some(shim) => {
            fs::copy(shim, sortie.join("bootx64.efi"))?;
            fs::copy(&bootloader, sortie.join("bouchaud-loader.efi"))?;
        }
        None => {
            fs::copy(&bootloader, sortie.join("bootx64.efi"))?;
        }
    }
    fs::copy(&noyau, sortie.join("kernel-x86_64"))?;
    fs::copy(&config, sortie.join("boot.json"))?;

    let mut total = 0u64;
    for entree in fs::read_dir(sortie)? {
        total += entree?.metadata()?.len();
    }
    println!(
        "BOUCHAUD_INSTALL_PAYLOAD_OK dir={} bytes={}",
        sortie.display(),
        total
    );
    Ok(())
}


// ===========================================================================
// BOUCHAUD_DISQUE_AB_V1 -- l'image A/B : ESP (shim) + META + SYS_A + SYS_B
// ===========================================================================
//
// Les GUID de type sont ceux de system/update-core/src/disque.rs (le shim les
// cherche ; le noyau les reconnaitra). Ils sont recopies ici en texte parce que
// ce constructeur est copie hors du depot par plusieurs scripts et ne peut pas
// dependre d'un chemin relatif. Une divergence n'est pas silencieuse : le shim
// ne trouverait pas META, retomberait en amorcage historique, et
// tools/ci/run_ab_rollback.sh echouerait (aucun BOUCHAUD_AB_BOOT).
const GUID_META: &str = "B0DC8A5D-0002-4B0D-9E21-424F55434844";
const GUID_SLOT_A: &str = "B0DC8A5D-0003-4B0D-9E21-424F55434844";
const GUID_SLOT_B: &str = "B0DC8A5D-0004-4B0D-9E21-424F55434844";
const GUID_RECOVERY: &str = "B0DC8A5D-0005-4B0D-9E21-424F55434844";
/// BOUCHAUD_STATE_AB_V1 : la partition des donnees utilisateur. MEME type que
/// la partition systeme de l'installateur historique (src/fs/gpt.rs,
/// TYPE_SYSTEME_BOUCHAUD) : le noyau la monte comme volume persistant
/// (`installation::monte_le_systeme_installe`). Une mise a jour reecrit un
/// slot, jamais elle.
const GUID_STATE: &str = "B0DC8A5D-0001-4B0D-9E21-424F55434844";

fn fat_depuis(fichiers: &[(&str, &Path)], sortie: &Path) -> Result<u64, Box<dyn Error>> {
    fat_depuis_taille(fichiers, sortie, None)
}

/// BOUCHAUD_SLOT_TAILLE_FIXE_V1 -- la taille d'un slot A/B est celle de la
/// PARTITION deja posee sur le support, pas celle que son contenu suggere.
/// Une mise a jour OTA ecrit l'image du slot dans la partition existante :
/// une image plus grande serait refusee (et une disposition qui change de
/// taille exigerait un reflash). `BO_AB_SLOT_OCTETS` fixe cette taille ; le
/// contenu doit y tenir avec la marge des structures FAT, sinon refus net.
fn taille_slot_fixe() -> Result<Option<u64>, Box<dyn Error>> {
    match env::var("BO_AB_SLOT_OCTETS") {
        Ok(v) if !v.is_empty() => {
            let t: u64 = v.parse().map_err(|_| "BO_AB_SLOT_OCTETS invalide")?;
            if t % MIB != 0 { return Err("BO_AB_SLOT_OCTETS doit etre un multiple de 1 Mio".into()); }
            Ok(Some(t))
        }
        _ => Ok(None),
    }
}

fn fat_depuis_taille(fichiers: &[(&str, &Path)], sortie: &Path, fixe: Option<u64>) -> Result<u64, Box<dyn Error>> {
    let mut besoin = 0u64;
    for (_, chemin) in fichiers { besoin += fs::metadata(chemin)?.len(); }
    let taille = match fixe {
        Some(t) => {
            // FAT32, grappes de 4 Kio : tables + repertoires + arrondis.
            let minimum = round_up_mib(besoin + besoin / 64 + 2 * MIB);
            if minimum > t {
                return Err(format!("slot trop petit : contenu {besoin} octets, minimum {minimum}, partition {t}").into());
            }
            // BOUCHAUD_SLOT_MARGE_V1 : prevenir avant la limite. Agrandir un
            // slot exige de reecrire tout le disque.
            let marge = t - minimum;
            eprintln!("SLOT_MARGE contenu={besoin} partition={t} marge={marge} alerte={}", (marge < SLOT_MARGE_ALERTE) as u8);
            t
        }
        None => round_up_mib(besoin + FAT_MIN_HEADROOM.max(besoin / 32)),
    };
    let fichier = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(sortie)?;
    fichier.set_len(taille)?;
    fatfs::format_volume(&fichier, fatfs::FormatVolumeOptions::new()
        .fat_type(fatfs::FatType::Fat32).bytes_per_cluster(4096).volume_label(*b"BOUCHAUDOS!"))?;
    let fsys = fatfs::FileSystem::new(&fichier, fatfs::FsOptions::new())?;
    {
        let racine = fsys.root_dir();
        for (cible, source) in fichiers {
            let mut dir = racine.clone();
            let morceaux: Vec<&str> = cible.split('/').collect();
            for m in &morceaux[..morceaux.len() - 1] {
                dir = match dir.open_dir(m) { Ok(d) => d, Err(_) => dir.create_dir(m)? };
            }
            copy_into_fat(&dir, morceaux[morceaux.len() - 1], source)?;
        }
    }
    fsys.unmount()?;
    Ok(taille)
}

/// Un slot = le contenu de `--charge-installation` (sans shim) : le chargeur
/// (`bootx64.efi`), le noyau, la configuration, et le ramdisk s'il existe.
fn fat_de_slot(charge: &Path, sortie: &Path) -> Result<u64, Box<dyn Error>> {
    fat_de_charge(charge, sortie, taille_slot_fixe()?)
}

/// RECOVERY garde sa taille calculee : `BO_AB_SLOT_OCTETS` ne vise que A/B.
fn fat_de_recovery(charge: &Path, sortie: &Path) -> Result<u64, Box<dyn Error>> {
    fat_de_charge(charge, sortie, None)
}

fn fat_de_charge(charge: &Path, sortie: &Path, fixe: Option<u64>) -> Result<u64, Box<dyn Error>> {
    let chargeur = if charge.join("bouchaud-loader.efi").is_file() { charge.join("bouchaud-loader.efi") } else { charge.join("bootx64.efi") };
    let noyau = charge.join("kernel-x86_64");
    let config = charge.join("boot.json");
    let ramdisk = charge.join("ramdisk");
    let mut fichiers: Vec<(&str, &Path)> = vec![
        ("efi/boot/bouchaud-loader.efi", &chargeur),
        ("kernel-x86_64", &noyau),
        ("boot.json", &config),
    ];
    if ramdisk.is_file() { fichiers.push(("ramdisk", &ramdisk)); }
    for (_, f) in &fichiers { if !f.is_file() { return Err(format!("slot: fichier absent {}", f.display()).into()); } }
    fat_depuis_taille(&fichiers, sortie, fixe)
}

fn cree_disque_ab(sortie: &Path, shim: &Path, meta: &Path, charge_a: &Path, charge_b: &Path, charge_r: Option<&Path>) -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let esp = temp.path().join("esp.img");
    let sa = temp.path().join("slot-a.img");
    let sb = temp.path().join("slot-b.img");
    fat_depuis(&[("efi/boot/bootx64.efi", shim)], &esp)?;
    fat_de_slot(charge_a, &sa)?;
    fat_de_slot(charge_b, &sb)?;
    let sr = temp.path().join("recovery.img");
    if let Some(r) = charge_r { fat_de_recovery(r, &sr)?; }
    let meta_octets = fs::metadata(meta)?.len();
    if meta_octets != MIB { return Err("META doit faire exactement 1 Mio (tools/update/meta.rs)".into()); }
    let mut parts: Vec<(&str, &Path, gpt::partition_types::Type)> = vec![
        ("BOUCHAUD-ESP", &esp, gpt::partition_types::EFI),
        ("BOUCHAUD-META", meta, gpt::partition_types::Type { guid: GUID_META, os: gpt::partition_types::OperatingSystem::Custom("Bouchaud".into()) }),
        ("BOUCHAUD-SYS-A", &sa, gpt::partition_types::Type { guid: GUID_SLOT_A, os: gpt::partition_types::OperatingSystem::Custom("Bouchaud".into()) }),
        ("BOUCHAUD-SYS-B", &sb, gpt::partition_types::Type { guid: GUID_SLOT_B, os: gpt::partition_types::OperatingSystem::Custom("Bouchaud".into()) }),
    ];
    // BOUCHAUD_RECOVERY_V1 : partition RECOVERY optionnelle, apres les slots.
    if charge_r.is_some() {
        parts.push(("BOUCHAUD-RECOVERY", &sr, gpt::partition_types::Type { guid: GUID_RECOVERY, os: gpt::partition_types::OperatingSystem::Custom("Bouchaud".into()) }));
    }
    // BOUCHAUD_BLACKBOX_VOLUME_V1 : partition de l'enregistreur de vol
    // (BO_AB_BLACKBOX_MIO), a zero, AVANT STATE. Le noyau l'ecrit par le volume
    // de la cle : le mode dedie refuse un disque qui porte META.
    let bb = temp.path().join("blackbox.img");
    let bb_mio: u64 = match env::var("BO_AB_BLACKBOX_MIO") {
        Ok(v) => v.parse().map_err(|_| "BO_AB_BLACKBOX_MIO : entier attendu")?,
        Err(_) => 0,
    };
    if bb_mio > 0 {
        File::create(&bb)?.set_len(bb_mio * MIB)?;
        parts.push(("BOUCHAUD-BLACKBOX", &bb, gpt::partition_types::LINUX_FS));
    }
    // BOUCHAUD_STATE_AB_V1 : STATE optionnelle (BO_AB_STATE_MIO), DERNIERE
    // partition, laissee a ZERO (fichier creux) : un volume tout a zero est
    // une zone persistante vide que le premier `sync` formate.
    let st = temp.path().join("state.img");
    let state_mio: u64 = match env::var("BO_AB_STATE_MIO") {
        Ok(v) => v.parse().map_err(|_| "BO_AB_STATE_MIO : entier attendu")?,
        Err(_) => 0,
    };
    if state_mio > 0 {
        if state_mio < 160 { return Err("BO_AB_STATE_MIO >= 160 (zone persistante de 128 Mio + en-tetes)".into()); }
        File::create(&st)?.set_len(state_mio * MIB)?;
        parts.push(("BOUCHAUD-STATE", &st, gpt::partition_types::Type { guid: GUID_STATE, os: gpt::partition_types::OperatingSystem::Custom("Bouchaud".into()) }));
    }
    let mut total = 2 * MIB;
    for (_, f, _) in &parts { total += round_up_mib(fs::metadata(f)?.len()) + MIB; }
    let mut disque = OpenOptions::new().create(true).truncate(true).read(true).write(true).open(sortie)?;
    disque.set_len(total)?;
    let mbr = gpt::mbr::ProtectiveMBR::with_lb_size(u32::try_from((total / 512) - 1).unwrap_or(0xFF_FF_FF_FF));
    mbr.overwrite_lba0(&mut disque)?;
    let bloc = gpt::disk::LogicalBlockSize::Lb512;
    let mut table = gpt::GptConfig::new().writable(true).initialized(false).logical_block_size(bloc)
        .create_from_device(Box::new(&mut disque), None)?;
    table.update_partitions(Default::default())?;
    let mut ids = Vec::new();
    for (nom, f, ty) in &parts {
        ids.push(table.add_partition(nom, round_up_mib(fs::metadata(f)?.len()), ty.clone(), 0, Some(2048))?);
    }
    let mut debuts = Vec::new();
    for id in &ids {
        let p = table.partitions().get(id).ok_or("partition absente")?;
        debuts.push((p.first_lba, p.bytes_start(bloc).map_err(|e| format!("{e:?}"))?));
    }
    table.write()?;
    for ((nom, f, _), (lba, debut)) in parts.iter().zip(debuts) {
        // STATE : le disque vient d'etre cree a la bonne taille, donc a zero.
        if *nom != "BOUCHAUD-STATE" && *nom != "BOUCHAUD-BLACKBOX" {
            disque.seek(io::SeekFrom::Start(debut))?;
            io::copy(&mut File::open(f)?, &mut disque)?;
        }
        println!("BOUCHAUD_AB_PARTITION nom={nom} premier_lba={lba} octets={}", fs::metadata(f)?.len());
    }
    println!("BOUCHAUD_DISQUE_AB_OK {}", sortie.display());
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    {
        let tous: Vec<_> = env::args_os().collect();
        if tous.len() >= 2 && tous[1] == *"--disque-ab" {
            if tous.len() != 7 && tous.len() != 8 {
                return Err("usage: image-builder --disque-ab <sortie.img> <shim.efi> <meta.img> <charge-slot-a> <charge-slot-b> [charge-recovery]".into());
            }
            let p = |i: usize| PathBuf::from(&tous[i]);
            let r = if tous.len() == 8 { Some(p(7)) } else { None };
            return cree_disque_ab(&p(2), &p(3), &p(4), &p(5), &p(6), r.as_deref());
        }
        // BOUCHAUD_UPDATED_V1 : l'image d'un slot seule -- ce que la chaine de
        // release livre a `updated`, octet pour octet ce que --disque-ab pose.
        if tous.len() >= 2 && tous[1] == *"--image-slot" {
            if tous.len() != 4 {
                return Err("usage: image-builder --image-slot <charge-slot> <sortie.img>".into());
            }
            let octets = fat_de_slot(&PathBuf::from(&tous[2]), &PathBuf::from(&tous[3]))?;
            println!("BOUCHAUD_IMAGE_SLOT_OK octets={octets} {}", PathBuf::from(&tous[3]).display());
            return Ok(());
        }
    }
    let mut args = env::args_os();
    let _program = args.next();
    let usage = "usage: image-builder <kernel-elf> <output-image> [min-width min-height] [ramdisk] [preboot-shim]\n       image-builder --charge-installation <kernel-elf> <dossier> [min-width min-height] [preboot-shim]";
    let premier = args.next().ok_or(usage)?;
    if premier == *"--charge-installation" {
        let kernel = PathBuf::from(args.next().ok_or(usage)?);
        let sortie = PathBuf::from(args.next().ok_or(usage)?);
        let reste: Vec<_> = args.collect();
        // Memes arguments, meme ordre et meme sens que le mode image : c'est
        // ce qui permet a l'appelant de passer exactement ce qu'il a passe
        // pour la cle.
        let (min, shim): (Option<(u64, u64)>, Option<PathBuf>) = match reste.as_slice() {
            [] => (None, None),
            [shim] => (None, Some(PathBuf::from(shim))),
            [w, h] => (
                Some((
                    w.to_string_lossy().parse()?,
                    h.to_string_lossy().parse()?,
                )),
                None,
            ),
            [w, h, shim] => (
                Some((
                    w.to_string_lossy().parse()?,
                    h.to_string_lossy().parse()?,
                )),
                Some(PathBuf::from(shim)),
            ),
            _ => return Err(usage.into()),
        };
        if !kernel.is_file() {
            return Err(format!("kernel ELF introuvable: {}", kernel.display()).into());
        }
        if let Some(chemin) = shim.as_ref() {
            if !chemin.is_file() {
                return Err(format!("preboot shim absent: {}", chemin.display()).into());
            }
        }
        return emet_charge_installation(&kernel, shim.as_deref(), min, &sortie);
    }
    let kernel = PathBuf::from(premier);
    let output = PathBuf::from(args.next().ok_or(usage)?);
    let rest: Vec<_> = args.collect();

    let (min_width, min_height, ramdisk, preboot_shim): (Option<u64>, Option<u64>, Option<PathBuf>, Option<PathBuf>) = match rest.as_slice() {
        [] => (None, None, None, None),
        [ramdisk] => (None, None, Some(PathBuf::from(ramdisk)), None),
        [width, height] => (Some(width.to_string_lossy().parse()?), Some(height.to_string_lossy().parse()?), None, None),
        [width, height, ramdisk] => (Some(width.to_string_lossy().parse()?), Some(height.to_string_lossy().parse()?), Some(PathBuf::from(ramdisk)), None),
        [width, height, ramdisk, shim] => (Some(width.to_string_lossy().parse()?), Some(height.to_string_lossy().parse()?), Some(PathBuf::from(ramdisk)), Some(PathBuf::from(shim))),
        _ => return Err(usage.into()),
    };

    if !kernel.is_file() { return Err(format!("kernel ELF introuvable: {}", kernel.display()).into()); }
    if let Some(path) = ramdisk.as_ref() { if !path.is_file() { return Err(format!("ramdisk introuvable: {}", path.display()).into()); } }
    if let Some(path) = preboot_shim.as_ref() { if !path.is_file() { return Err(format!("preboot shim introuvable: {}", path.display()).into()); } }
    if let Some(parent) = output.parent() { fs::create_dir_all(parent)?; }

    if let (Some(width), Some(height)) = (min_width, min_height) {
        if (width != 0 || height != 0) && (width == 0 || height == 0) {
            return Err("min-width et min-height doivent etre tous deux nuls ou non nuls".into());
        }
        if width != 0 && height != 0 {
            if preboot_shim.is_none() {
                println!("BOUCHAUD_UEFI_FB_REQUEST min={}x{}", width, height);
            } else {
                println!("BOUCHAUD_UEFI_FB_PREBOOT_OWNS_MODE fallback_min={}x{}", width, height);
            }
        }
    }
    let config = configuration(
        min_width.zip(min_height),
        preboot_shim.is_some(),
    );

    let mut image = UefiBoot::new(&kernel);
    image.set_boot_config(&config);
    if let Some(path) = ramdisk.as_ref() {
        println!("BOUCHAUD_UEFI_RAMDISK_EMBED {}", path.display());
        if let Some(shim) = preboot_shim.as_ref() { println!("BOUCHAUD_UEFI_PREBOOT_SHIM {}", shim.display()); }
        create_large_ramdisk_image(&image, path, preboot_shim.as_deref(), &output)?;
    } else {
        image.create_disk_image(&output)?;
    }
    println!("BOUCHAUD_UEFI_IMAGE_OK {}", output.display());
    Ok(())
}
