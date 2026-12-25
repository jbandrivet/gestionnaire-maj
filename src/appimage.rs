//! Mises à jour des AppImage : les fichiers posés à la main (Téléchargements,
//! Applications, Bureau…). Tout se fait avec le compte de l'utilisateur, sans
//! mot de passe : rien n'est installé dans le système.
//!
//! D'où vient la nouvelle version ?
//!   1. l'information de mise à jour écrite dans l'AppImage (section .upd_info) :
//!      « gh-releases-zsync|auteur|dépôt|latest|modèle » ou « zsync|adresse » ;
//!   2. sinon une petite liste de logiciels connus publiés sur GitHub.
//! Les AppImage dont on ne connaît pas la source sont laissées de côté.

use crate::commun::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Logiciels connus qui n'indiquent pas d'où ils viennent :
/// (nom du fichier chez l'utilisateur, dépôt GitHub, nom du fichier publié).
/// Le premier qui correspond l'emporte.
const SOURCES: &[(&str, &str, &str)] = &[
    ("arduino-ide_*", "arduino/arduino-ide", "arduino-ide_*_Linux_64bit.AppImage"),
    ("imager_*", "raspberrypi/rpi-imager", "Raspberry_Pi_Imager-*-desktop-x86_64.AppImage"),
    ("raspberry_pi_imager-*-desktop-*", "raspberrypi/rpi-imager", "Raspberry_Pi_Imager-*-desktop-x86_64.AppImage"),
    ("session-desktop-linux-*", "session-foundation/session-desktop", "session-desktop-linux-x86_64-*.AppImage"),
    ("freecad_*", "FreeCAD/FreeCAD", "FreeCAD_*-Linux-x86_64*.AppImage"),
    ("joplin-*", "laurent22/joplin", "Joplin-*.AppImage"),
    ("obsidian-*", "obsidianmd/obsidian-releases", "Obsidian-*.AppImage"),
    ("stellarium-*-qt5-*", "Stellarium/stellarium", "Stellarium-*-qt5-x86_64.AppImage"),
    ("stellarium-*", "Stellarium/stellarium", "Stellarium-*-qt6-x86_64.AppImage"),
    ("orcaslicer_*", "SoftFever/OrcaSlicer", "OrcaSlicer_Linux_AppImage_Ubuntu2404_V*.AppImage"),
    ("ultimaker-cura-*", "Ultimaker/Cura", "UltiMaker-Cura-*-linux-X64.AppImage"),
];

/// Mots qui désignent un autre processeur dans le nom d'un fichier publié.
const AUTRES_ARCH: [&str; 6] = ["arm64", "aarch64", "armhf", "armv7", "i386", "i686"];

#[derive(Clone, Debug, PartialEq)]
enum Source {
    GitHub { depot: String, tag: String, modele: String },
    Zsync(String),
}

impl Source {
    /// Clé stable d'une version à l'autre, pour les réglages.
    fn cle_application(&self) -> String {
        match self {
            Source::GitHub { depot, .. } => format!("appimage:{depot}"),
            Source::Zsync(u) => format!("appimage:{u}"),
        }
    }

    fn cle(&self) -> String {
        match self {
            Source::GitHub { depot, tag, modele } => format!("gh|{depot}|{tag}|{modele}"),
            Source::Zsync(u) => format!("zsync|{u}"),
        }
    }
}

#[derive(Clone, Debug)]
struct Locale {
    chemin: PathBuf,
    version: Option<String>,
    source: Source,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Distant {
    version: String,
    url: String,
    nom: String,
    taille: u64,
    sha256: Option<String>,
    sha1: Option<String>,
    page: String,
}

// ---------------------------------------------------------------------------
//  Outils
// ---------------------------------------------------------------------------

/// Motif avec « * », sans tenir compte des majuscules.
fn motif(m: &str, t: &str) -> bool {
    let m = m.to_ascii_lowercase();
    let t = t.to_ascii_lowercase();
    let parts: Vec<&str> = m.split('*').collect();
    if parts.len() == 1 {
        return m == t;
    }
    let (premier, dernier) = (parts[0], parts[parts.len() - 1]);
    if !t.starts_with(premier) {
        return false;
    }
    let mut pos = premier.len();
    for p in &parts[1..parts.len() - 1] {
        match t[pos..].find(p) {
            Some(i) => pos += i + p.len(),
            None => return false,
        }
    }
    t.len() >= pos + dernier.len() && t[pos..].ends_with(dernier)
}

/// Version écrite dans un nom de fichier : « 2.3.8 » pour « arduino-ide_2.3.8_Linux_64bit.AppImage ».
pub fn version_dans_nom(nom: &str) -> Option<String> {
    let base = if nom.to_ascii_lowercase().ends_with(".appimage") { &nom[..nom.len() - 9] } else { nom };
    base.split(|c: char| "_- ()".contains(c))
        .map(|m| m.trim_start_matches(['v', 'V']))
        .find(|m| m.starts_with(|c: char| c.is_ascii_digit()) && m.contains('.') && m.chars().all(|c| c.is_ascii_alphanumeric() || c == '.'))
        .map(|m| m.trim_end_matches('.').to_string())
}

fn maintenant() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn telecharger_texte(url: &str, plage: bool) -> Option<Vec<u8>> {
    let mut c = Command::new("curl");
    c.args(["-fsSL", "-m", "30", "--proto", "=https", "--proto-redir", "=https", "-A", "gestionnaire-maj"]);
    if url.starts_with("https://api.github.com/") {
        c.args(["-H", "Accept: application/vnd.github+json"]);
    }
    if plage {
        c.args(["-r", "0-16383"]);
    }
    let o = c.arg(url).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    o.status.success().then_some(o.stdout)
}

fn empreinte(chemin: &Path, outil: &str) -> Option<String> {
    let o = Command::new(outil).arg(chemin).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    let t = String::from_utf8_lossy(&o.stdout);
    let h = t.split_whitespace().next()?.to_ascii_lowercase();
    (o.status.success() && h.len() >= 40).then_some(h)
}

/// SHA-256 d'un gros fichier, gardé en cache tant qu'il ne change pas.
fn sha256_cache(chemin: &Path) -> Option<String> {
    let md = fs::metadata(chemin).ok()?;
    let f = dossier_cache().join("empreintes.json");
    let mut cache: HashMap<String, (u64, i64, String)> =
        fs::read_to_string(&f).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let cle = chemin.display().to_string();
    if let Some((t, m, h)) = cache.get(&cle) {
        if *t == md.len() && *m == md.mtime() {
            return Some(h.clone());
        }
    }
    let h = empreinte(chemin, "sha256sum")?;
    cache.retain(|k, _| Path::new(k).exists());
    cache.insert(cle, (md.len(), md.mtime(), h.clone()));
    let _ = fs::create_dir_all(dossier_cache());
    let _ = fs::write(&f, serde_json::to_string(&cache).unwrap_or_default());
    Some(h)
}

// ---------------------------------------------------------------------------
//  Reconnaître une AppImage et sa source
// ---------------------------------------------------------------------------

/// Programme Linux (ELF) qui est une AppImage : signature « AI » + type 1 ou 2
/// à l'octet 8, ou extension .AppImage (certains outils de fabrication
/// n'écrivent pas la signature complète).
fn est_appimage(chemin: &Path) -> bool {
    let Ok(md) = fs::metadata(chemin) else { return false };
    if !md.is_file() || md.len() < 1_000_000 {
        return false;
    }
    let mut h = [0u8; 11];
    let Ok(mut f) = fs::File::open(chemin) else { return false };
    if f.read_exact(&mut h).is_err() {
        return false;
    }
    let extension = chemin.extension().is_some_and(|x| x.eq_ignore_ascii_case("appimage"));
    &h[0..4] == b"\x7fELF" && (extension || (&h[8..10] == b"AI" && (h[10] == 1 || h[10] == 2)))
}

fn est_elf(chemin: &Path) -> bool {
    let mut h = [0u8; 4];
    fs::File::open(chemin).and_then(|mut f| f.read_exact(&mut h)).is_ok() && &h == b"\x7fELF"
}

/// Contenu de la section .upd_info d'une AppImage (ELF 64 bits petit-boutiste).
fn lire_upd_info(chemin: &Path) -> Option<String> {
    let mut f = fs::File::open(chemin).ok()?;
    let mut h = [0u8; 64];
    f.read_exact(&mut h).ok()?;
    if &h[0..4] != b"\x7fELF" || h[4] != 2 || h[5] != 1 {
        return None;
    }
    let u16_ = |o: usize| u16::from_le_bytes([h[o], h[o + 1]]) as u64;
    let shoff = u64::from_le_bytes(h[0x28..0x30].try_into().ok()?);
    let (shentsize, shnum, shstrndx) = (u16_(0x3A), u16_(0x3C), u16_(0x3E));
    if shentsize != 64 || shnum == 0 || shnum > 1000 || shstrndx >= shnum {
        return None;
    }
    let mut sh = vec![0u8; (shnum * 64) as usize];
    f.seek(SeekFrom::Start(shoff)).ok()?;
    f.read_exact(&mut sh).ok()?;
    let section = |i: u64| -> (usize, u64, u64) {
        let b = &sh[(i * 64) as usize..(i * 64 + 64) as usize];
        (
            u32::from_le_bytes(b[0..4].try_into().unwrap()) as usize,
            u64::from_le_bytes(b[0x18..0x20].try_into().unwrap()),
            u64::from_le_bytes(b[0x20..0x28].try_into().unwrap()),
        )
    };
    let (_, stroff, strsize) = section(shstrndx);
    let mut noms = vec![0u8; strsize.min(65536) as usize];
    f.seek(SeekFrom::Start(stroff)).ok()?;
    f.read_exact(&mut noms).ok()?;
    for i in 0..shnum {
        let (n, off, taille) = section(i);
        let nom: Vec<u8> = noms.get(n..)?.iter().take_while(|b| **b != 0).copied().collect();
        if nom == b".upd_info" {
            let mut v = vec![0u8; taille.min(1024) as usize];
            f.seek(SeekFrom::Start(off)).ok()?;
            f.read_exact(&mut v).ok()?;
            let t: String = String::from_utf8_lossy(&v).trim_end_matches('\0').trim().to_string();
            return (!t.is_empty()).then_some(t);
        }
    }
    None
}

fn source_de(upd: &str) -> Option<Source> {
    let c: Vec<&str> = upd.split('|').collect();
    match c.first().copied() {
        Some("gh-releases-zsync") | Some("gh-releases-direct") if c.len() >= 5 => Some(Source::GitHub {
            depot: format!("{}/{}", c[1], c[2]),
            tag: c[3].to_string(),
            modele: c[4].trim_end_matches(".zsync").to_string(),
        }),
        Some("zsync") if c.len() >= 2 && c[1].starts_with("https://") => Some(Source::Zsync(c[1].to_string())),
        _ => None,
    }
}

fn depot_valide(d: &str) -> bool {
    let p: Vec<&str> = d.split('/').collect();
    p.len() == 2 && p.iter().all(|x| !x.is_empty() && x.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)))
}

fn analyser(chemin: &Path) -> Option<Locale> {
    if !est_appimage(chemin) {
        return None;
    }
    let nom = chemin.file_name()?.to_string_lossy().to_string();
    let source = lire_upd_info(chemin).and_then(|u| source_de(&u)).or_else(|| {
        if std::env::consts::ARCH != "x86_64" {
            return None;
        }
        SOURCES.iter().find(|(local, _, _)| motif(local, &nom)).map(|(_, depot, modele)| Source::GitHub {
            depot: depot.to_string(),
            tag: "latest".into(),
            modele: modele.to_string(),
        })
    })?;
    if let Source::GitHub { depot, .. } = &source {
        if !depot_valide(depot) {
            return None;
        }
    }
    Some(Locale { chemin: chemin.to_path_buf(), version: version_dans_nom(&nom), source })
}

// ---------------------------------------------------------------------------
//  Nouvelle version publiée
// ---------------------------------------------------------------------------

fn github(depot: &str, tag: &str, modele: &str, cache: bool) -> Option<Distant> {
    let url = if tag == "latest" {
        format!("https://api.github.com/repos/{depot}/releases/latest")
    } else {
        format!("https://api.github.com/repos/{depot}/releases/tags/{tag}")
    };
    // Une heure de cache : GitHub limite à 60 demandes par heure sans compte.
    let fcache = dossier_cache().join("appimages-github.json");
    let mut memo: HashMap<String, (u64, serde_json::Value)> =
        fs::read_to_string(&fcache).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let j = match memo.get(&url) {
        Some((t, j)) if cache && maintenant().saturating_sub(*t) < 3600 => j.clone(),
        _ => {
            let j: serde_json::Value = serde_json::from_slice(&telecharger_texte(&url, false)?).ok()?;
            memo.retain(|_, (t, _)| maintenant().saturating_sub(*t) < 3600);
            memo.insert(url.clone(), (maintenant(), j.clone()));
            let _ = fs::create_dir_all(dossier_cache());
            let _ = fs::write(&fcache, serde_json::to_string(&memo).unwrap_or_default());
            j
        }
    };
    let tag_nom = j.get("tag_name")?.as_str()?.to_string();
    let modele_bas = modele.to_ascii_lowercase();
    let prefixe = format!("https://github.com/{depot}/releases/download/");
    let a = j.get("assets")?.as_array()?.iter().find(|a| {
        let n = a.get("name").and_then(|x| x.as_str()).unwrap_or("");
        let bas = n.to_ascii_lowercase();
        motif(modele, n) && !AUTRES_ARCH.iter().any(|x| bas.contains(x) && !modele_bas.contains(x))
    })?;
    let nom = a.get("name")?.as_str()?.to_string();
    let url = a.get("browser_download_url")?.as_str()?.to_string();
    if !url.starts_with(&prefixe) || nom.contains('/') {
        return None;
    }
    let sha256 = a
        .get("digest")
        .and_then(|d| d.as_str())
        .and_then(|d| d.strip_prefix("sha256:"))
        .map(|d| d.to_ascii_lowercase());
    let version = version_dans_nom(&tag_nom).or_else(|| version_dans_nom(&nom)).unwrap_or_else(|| tag_nom.trim_start_matches('v').to_string());
    Some(Distant {
        version,
        url,
        nom,
        taille: a.get("size").and_then(|s| s.as_u64()).unwrap_or(0),
        sha256,
        sha1: None,
        page: format!("https://github.com/{depot}/releases/tag/{tag_nom}"),
    })
}

fn zsync(url: &str) -> Option<Distant> {
    let brut = telecharger_texte(url, true)?;
    let fin = brut.windows(2).position(|w| w == b"\n\n").unwrap_or(brut.len().min(4096));
    let entete = String::from_utf8_lossy(&brut[..fin]).to_string();
    let champ = |k: &str| entete.lines().find_map(|l| l.strip_prefix(k).map(|v| v.trim().to_string()));
    let nom = champ("Filename:")?;
    let lien = champ("URL:")?;
    let lien = if lien.starts_with("https://") {
        lien
    } else if lien.contains("://") {
        return None;
    } else {
        format!("{}/{}", url.rsplit_once('/')?.0, lien)
    };
    if nom.contains('/') {
        return None;
    }
    Some(Distant {
        version: version_dans_nom(&nom).unwrap_or_default(),
        url: lien,
        nom,
        taille: champ("Length:").and_then(|l| l.parse().ok()).unwrap_or(0),
        sha256: None,
        sha1: champ("SHA-1:").map(|s| s.to_ascii_lowercase()),
        page: url.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default(),
    })
}

fn distant(s: &Source, cache: bool) -> Option<Distant> {
    match s {
        Source::GitHub { depot, tag, modele } => github(depot, tag, modele, cache),
        Source::Zsync(u) => zsync(u),
    }
}

/// Faut-il remplacer le fichier local ? None = impossible à dire.
fn a_remplacer(l: &Locale, d: &Distant) -> Option<bool> {
    if let (Some(vl), false) = (&l.version, d.version.is_empty()) {
        return Some(plus_recente(&d.version, vl));
    }
    if let Some(h) = &d.sha256 {
        return Some(sha256_cache(&l.chemin)? != *h);
    }
    if let Some(h) = &d.sha1 {
        return Some(empreinte(&l.chemin, "sha1sum")? != *h);
    }
    None
}

// ---------------------------------------------------------------------------
//  Où chercher
// ---------------------------------------------------------------------------

fn dossier_xdg(nom: &str) -> Option<PathBuf> {
    let o = Command::new("xdg-user-dir").arg(nom).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    let p = PathBuf::from(String::from_utf8_lossy(&o.stdout).trim());
    (p.is_dir() && p != maison()).then_some(p)
}

fn ecriture_permise(d: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(d.as_os_str().as_bytes()) else { return false };
    unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 }
}

/// Fichiers .desktop de l'utilisateur (menu, Bureau, démarrage).
fn lanceurs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    let mut dossiers = vec![maison().join(".local/share/applications"), maison().join(".config/autostart")];
    dossiers.extend(dossier_xdg("DESKTOP"));
    for d in dossiers {
        if let Ok(it) = fs::read_dir(&d) {
            v.extend(it.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "desktop")));
        }
    }
    v
}

/// AppImage lancées par un raccourci du menu (Exec=/chemin/x.AppImage).
fn appimages_des_lanceurs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    for f in lanceurs() {
        let Ok(t) = fs::read_to_string(&f) else { continue };
        for l in t.lines() {
            let Some(exec) = l.strip_prefix("Exec=").or_else(|| l.strip_prefix("TryExec=")) else { continue };
            let exec = exec.trim();
            let chemin = if let Some(r) = exec.strip_prefix('"') { r.split('"').next() } else { exec.split_whitespace().next() };
            if let Some(c) = chemin {
                if c.starts_with('/') && c.to_ascii_lowercase().ends_with(".appimage") {
                    v.push(PathBuf::from(c));
                }
            }
        }
    }
    v
}

pub fn dossiers_surveilles() -> Vec<PathBuf> {
    if let Some(d) = std::env::var_os("GMAJ_DOSSIERS_APPIMAGE") {
        return std::env::split_paths(&d).collect();
    }
    let m = maison();
    let mut v = vec![m.join("Applications"), m.join("AppImages"), m.join(".local/bin"), m.join("bin")];
    v.extend(dossier_xdg("DOWNLOAD"));
    v.extend(dossier_xdg("DESKTOP"));
    v.push(m.clone());
    let mut vus = HashSet::new();
    v.retain(|d| d.is_dir() && vus.insert(d.clone()));
    v
}

fn candidats() -> Vec<PathBuf> {
    let mut v = Vec::new();
    for d in dossiers_surveilles() {
        let Ok(it) = fs::read_dir(&d) else { continue };
        for e in it.flatten() {
            let p = e.path();
            let nom = e.file_name().to_string_lossy().to_ascii_lowercase();
            // dans les dossiers de programmes, une AppImage peut ne pas avoir l'extension
            let dossier_prog = d.ends_with(".local/bin") || d.ends_with("bin") || d.ends_with("Applications") || d.ends_with("AppImages");
            if nom.ends_with(".appimage") || (dossier_prog && !nom.contains('.')) {
                v.push(p);
            }
        }
    }
    if std::env::var_os("GMAJ_DOSSIERS_APPIMAGE").is_none() {
        v.extend(appimages_des_lanceurs());
    }
    let mut vus = HashSet::new();
    v.retain(|p| {
        let vrai = fs::canonicalize(p).unwrap_or_else(|_| p.clone());
        vus.insert(vrai) && p.parent().is_some_and(ecriture_permise)
    });
    v
}

fn taille(p: &Path) -> u64 {
    fs::metadata(p).map(|m| m.len()).unwrap_or(0)
}

fn joli_nom(l: &Locale, d: &Distant) -> String {
    match &l.source {
        Source::GitHub { depot, .. } => depot.rsplit('/').next().unwrap_or(depot).to_string(),
        Source::Zsync(_) => d.nom.split(|c: char| c == '-' || c == '_').next().unwrap_or(&d.nom).to_string(),
    }
}

/// Ajoute aux résultats les AppImage qui ont une version plus récente.
pub fn chercher(r: &mut Recherche) {
    // Une seule copie par logiciel et par dossier : la plus récente
    // (« Téléchargements » garde souvent les anciennes versions).
    let mut retenues: HashMap<(PathBuf, String), Locale> = HashMap::new();
    for c in candidats() {
        let Some(l) = analyser(&c) else { continue };
        let k = (c.parent().map(Path::to_path_buf).unwrap_or_default(), l.source.cle());
        let garder = match retenues.get(&k) {
            None => true,
            Some(a) => match (&l.version, &a.version) {
                // même version : la plus grosse copie (une copie abîmée est souvent minuscule)
                (Some(v), Some(w)) if v == w => taille(&l.chemin) > taille(&a.chemin),
                (Some(v), Some(w)) => plus_recente(v, w),
                (Some(_), None) => true,
                _ => false,
            },
        };
        if garder {
            retenues.insert(k, l);
        }
    }
    let mut connus: HashMap<String, Option<Distant>> = HashMap::new();
    let mut liste: Vec<Locale> = retenues.into_values().collect();
    liste.sort_by(|a, b| a.chemin.cmp(&b.chemin));
    for l in liste {
        let d = connus.entry(l.source.cle()).or_insert_with(|| distant(&l.source, true)).clone();
        let Some(d) = d else { continue };
        if a_remplacer(&l, &d) != Some(true) {
            continue;
        }
        let nom = l.chemin.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let dossier = l.chemin.parent().map(|p| p.display().to_string()).unwrap_or_default();
        r.majs.push(Maj {
            nom,
            resume: format!("Application « {} » (AppImage)", joli_nom(&l, &d)),
            description: format!(
                "Application AppImage rangée dans {dossier}.\nSource : {}\nNouveau fichier : {}\n\nL'ancien fichier est mis à la corbeille et les raccourcis qui le lançaient sont corrigés.",
                d.page, d.nom
            ),
            ancienne: l.version.clone().unwrap_or_default(),
            nouvelle: d.version.clone(),
            taille: d.taille,
            groupe: Groupe::AppImage,
            fichier: l.chemin.display().to_string(),
            cle: l.source.cle_application(),
            t_installe: date_fichier(&l.chemin),
        });
    }
}

// ---------------------------------------------------------------------------
//  Installation (gestionnaire-maj --maj-appimage <fichier>)
// ---------------------------------------------------------------------------

fn dire(t: &str) {
    let mut s = std::io::stdout().lock();
    let _ = writeln!(s, "{t}");
    let _ = s.flush();
}

fn telecharger_fichier(url: &str, dest: &Path, taille: u64, nom: &str) -> bool {
    let Ok(mut ch) = Command::new("curl")
        .args(["-fsSL", "-m", "3600", "--proto", "=https", "--proto-redir", "=https", "-A", "gestionnaire-maj", "-o"])
        .arg(dest)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
    else {
        return false;
    };
    let etiquette = nom.replace(':', " ");
    loop {
        match ch.try_wait() {
            Ok(Some(s)) => {
                if !s.success() {
                    let mut e = String::new();
                    if let Some(mut f) = ch.stderr.take() {
                        let _ = f.read_to_string(&mut e);
                    }
                    if !e.trim().is_empty() {
                        dire(e.trim());
                    }
                }
                return s.success();
            }
            Ok(None) => {
                if taille > 0 {
                    let fait = fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
                    let pct = (fait as f64 * 100.0 / taille as f64).min(100.0);
                    dire(&format!("@@dlstatus:{etiquette}:{pct:.1}:{} sur {}", taille_lisible(fait), taille_lisible(taille)));
                }
                std::thread::sleep(Duration::from_millis(500));
            }
            Err(_) => return false,
        }
    }
}

/// Remplace l'ancien chemin par le nouveau dans les raccourcis de l'utilisateur.
fn corriger_lanceurs(ancien: &Path, nouveau: &Path) {
    let (a, n) = (ancien.display().to_string(), nouveau.display().to_string());
    for f in lanceurs() {
        let Ok(t) = fs::read_to_string(&f) else { continue };
        if !t.contains(&a) {
            continue;
        }
        let corrige: String = t
            .lines()
            .map(|l| if l.starts_with("Exec=") || l.starts_with("TryExec=") { l.replace(&a, &n) } else { l.to_string() })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        if corrige != t && fs::write(&f, corrige).is_ok() {
            dire(&format!("Raccourci corrigé : {}", f.display()));
        }
    }
}

fn a_la_corbeille(p: &Path) -> bool {
    Command::new("gio")
        .arg("trash")
        .arg(p)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn installer(fichier: &str) -> i32 {
    let ancien = PathBuf::from(fichier);
    let nom_ancien = ancien.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    dire(&format!("@@ETAPE:Recherche de la nouvelle version de {nom_ancien}"));
    let Some(l) = analyser(&ancien) else {
        dire(&format!("{fichier} n'est pas une AppImage dont la source est connue."));
        return 1;
    };
    let Some(d) = distant(&l.source, false) else {
        dire("Impossible de joindre le site qui publie ce logiciel.");
        return 1;
    };
    if a_remplacer(&l, &d) != Some(true) {
        dire(&format!("{nom_ancien} est déjà à jour."));
        return 0;
    }
    let dossier = ancien.parent().map(Path::to_path_buf).unwrap_or_default();
    // Le nom portait la version : le nouveau fichier prend le nom publié. Sinon on garde le nom.
    let nouveau = if l.version.is_some() { dossier.join(&d.nom) } else { ancien.clone() };
    let partiel = dossier.join(format!(".{}.partiel", d.nom));
    let _ = fs::remove_file(&partiel);
    if std::env::var_os("GMAJ_SIMULER").is_some() {
        dire(&format!("(simulation) {} → {}", d.url, nouveau.display()));
        return 0;
    }
    dire(&format!("@@ETAPE:Téléchargement de {}", d.nom));
    dire(&format!("Depuis {}", d.url));
    if !telecharger_fichier(&d.url, &partiel, d.taille, &d.nom) {
        let _ = fs::remove_file(&partiel);
        dire("Le téléchargement a échoué.");
        return 1;
    }
    dire("@@ETAPE:Vérification du fichier");
    let taille = fs::metadata(&partiel).map(|m| m.len()).unwrap_or(0);
    let bon = if d.taille > 0 && taille != d.taille {
        dire(&format!("Taille inattendue ({taille} au lieu de {}).", d.taille));
        false
    } else if let Some(h) = &d.sha256 {
        empreinte(&partiel, "sha256sum").as_deref() == Some(h.as_str())
    } else if let Some(h) = &d.sha1 {
        empreinte(&partiel, "sha1sum").as_deref() == Some(h.as_str())
    } else {
        dire("Aucune empreinte publiée : seule la taille a pu être vérifiée.");
        true
    };
    if !bon || !est_elf(&partiel) {
        let _ = fs::remove_file(&partiel);
        dire("Le fichier téléchargé est abîmé ou n'est pas une AppImage : rien n'a été remplacé.");
        return 1;
    }
    dire("Empreinte vérifiée.");
    let mode = fs::metadata(&ancien).map(|m| m.permissions().mode() & 0o777).unwrap_or(0o755) | 0o111;
    let _ = fs::set_permissions(&partiel, fs::Permissions::from_mode(mode));
    dire("@@ETAPE:Remplacement de l'ancienne version");
    if nouveau == ancien {
        if !a_la_corbeille(&ancien) {
            dire("L'ancienne version n'a pas pu aller à la corbeille : elle est remplacée.");
        }
        if fs::rename(&partiel, &nouveau).is_err() {
            dire("Impossible de mettre le nouveau fichier en place.");
            return 1;
        }
    } else {
        if fs::rename(&partiel, &nouveau).is_err() {
            let _ = fs::remove_file(&partiel);
            dire("Impossible de mettre le nouveau fichier en place.");
            return 1;
        }
        corriger_lanceurs(&ancien, &nouveau);
        if a_la_corbeille(&ancien) {
            dire(&format!("{nom_ancien} est à la corbeille."));
        } else {
            dire(&format!("{nom_ancien} n'a pas pu aller à la corbeille : il est resté en place."));
        }
    }
    dire(&format!("{} est installé (version {}).", nouveau.display(), d.version));
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_et_motifs() {
        assert_eq!(version_dans_nom("arduino-ide_2.3.8_Linux_64bit(1).AppImage").as_deref(), Some("2.3.8"));
        assert_eq!(version_dans_nom("session-desktop-linux-x86_64-1.18.0.AppImage").as_deref(), Some("1.18.0"));
        assert_eq!(version_dans_nom("OrcaSlicer_Linux_AppImage_Ubuntu2404_V2.5.3.AppImage").as_deref(), Some("2.5.3"));
        assert_eq!(version_dans_nom("v2.0.12").as_deref(), Some("2.0.12"));
        assert_eq!(version_dans_nom("LM_Studio.AppImage"), None);
        assert!(motif("arduino-ide_*", "arduino-ide_2.3.8_Linux_64bit.AppImage"));
        assert!(motif("Raspberry_Pi_Imager-*-desktop-x86_64.AppImage", "Raspberry_Pi_Imager-v2.0.12-desktop-x86_64.AppImage"));
        assert!(!motif("Raspberry_Pi_Imager-*-desktop-x86_64.AppImage", "Raspberry_Pi_Imager-v2.0.12-cli-x86_64.AppImage"));
        assert!(motif("stellarium-*-qt5-*", "Stellarium-25.1-qt5-x86_64.AppImage"));
        assert_eq!(
            source_de("gh-releases-zsync|tangency-labs|solidcraft|latest|solidcraft-*-linux-x86_64.AppImage.zsync"),
            Some(Source::GitHub { depot: "tangency-labs/solidcraft".into(), tag: "latest".into(), modele: "solidcraft-*-linux-x86_64.AppImage".into() })
        );
        assert_eq!(source_de("zsync|http://exemple.org/a.zsync"), None);
    }
}

#[cfg(test)]
mod essai_reel {
    use super::*;

    /// cargo test --release essai_reel -- --ignored --nocapture
    #[test]
    #[ignore]
    fn sur_cet_ordinateur() {
        println!("dossiers : {:?}", dossiers_surveilles());
        for c in candidats() {
            let l = analyser(&c);
            println!("{} → {:?}", c.display(), l.as_ref().map(|l| (&l.version, l.source.cle())));
            if let Some(l) = l {
                let d = distant(&l.source, true);
                println!("    distant : {:?}", d.as_ref().map(|d| (&d.version, &d.nom)));
                if let Some(d) = d {
                    println!("    à remplacer : {:?}", a_remplacer(&l, &d));
                }
            }
        }
    }
}
