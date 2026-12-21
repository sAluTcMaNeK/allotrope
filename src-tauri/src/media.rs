//! Module audio / vidéo : conversion et compression avec FFmpeg.
//!
//! FFmpeg est un programme séparé (« sidecar » Tauri, voir `bundle.externalBin` dans tauri.conf.json),
//! installé par `scripts/telecharger-ffmpeg.mjs`. C'est une build **LGPL** : pas de x264 ;
//! le H.264 est encodé avec OpenH264 (licence BSD de Cisco).
//!
//! Organisation :
//! - `lire_infos` lit les informations (durée, définition, codecs) qu'affiche `ffmpeg -i` ;
//! - `arguments_conversion` et `arguments_compression` construisent la ligne de commande FFmpeg
//!   (fonctions pures, testables) ;
//! - `Recherche` compare le poids obtenu à la cible et corrige le réglage de l'essai suivant ;
//! - `traiter_media` lance FFmpeg et envoie la progression à l'interface en temps réel.

use crate::compression::{cible_pour_taux, nom_compresse};
use crate::conversion::{creer_fichier_libre, extension_de, nom_sans_extension};
use crate::tr;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use tauri::ipc::Channel;
use tauri::AppHandle;
use tauri_plugin_shell::process::{CommandChild, CommandEvent};
use tauri_plugin_shell::ShellExt;

// --- Formats ---

/// Formats audio / vidéo que l'on sait produire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FormatMedia {
    Mp4,
    Webm,
    Mkv,
    Mov,
    Gif,
    Mp3,
    M4a,
    Ogg,
    Opus,
    Flac,
    Wav,
}

impl FormatMedia {
    pub fn extension(self) -> &'static str {
        match self {
            FormatMedia::Mp4 => "mp4",
            FormatMedia::Webm => "webm",
            FormatMedia::Mkv => "mkv",
            FormatMedia::Mov => "mov",
            FormatMedia::Gif => "gif",
            FormatMedia::Mp3 => "mp3",
            FormatMedia::M4a => "m4a",
            FormatMedia::Ogg => "ogg",
            FormatMedia::Opus => "opus",
            FormatMedia::Flac => "flac",
            FormatMedia::Wav => "wav",
        }
    }

    fn depuis_extension(extension: &str) -> Option<Self> {
        match extension {
            "mp4" | "m4v" => Some(FormatMedia::Mp4),
            "webm" => Some(FormatMedia::Webm),
            "mkv" => Some(FormatMedia::Mkv),
            "mov" => Some(FormatMedia::Mov),
            "gif" => Some(FormatMedia::Gif),
            "mp3" => Some(FormatMedia::Mp3),
            "m4a" | "aac" => Some(FormatMedia::M4a),
            "ogg" | "oga" => Some(FormatMedia::Ogg),
            "opus" => Some(FormatMedia::Opus),
            "flac" => Some(FormatMedia::Flac),
            "wav" => Some(FormatMedia::Wav),
            _ => None,
        }
    }

    /// Vrai pour les formats qui ne contiennent que du son.
    fn est_audio(self) -> bool {
        matches!(
            self,
            FormatMedia::Mp3 | FormatMedia::M4a | FormatMedia::Ogg | FormatMedia::Opus | FormatMedia::Flac | FormatMedia::Wav
        )
    }
}

/// Extensions reconnues comme vidéo (le GIF, souvent animé, est classé ici).
pub const EXTENSIONS_VIDEO: &[&str] = &[
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "flv", "mpg", "mpeg", "ts", "mts", "m2ts", "3gp", "ogv", "gif",
];
/// Extensions reconnues comme audio.
pub const EXTENSIONS_AUDIO: &[&str] = &[
    "mp3", "wav", "flac", "ogg", "oga", "m4a", "aac", "opus", "wma", "aiff", "aif", "ac3", "amr", "mka",
];

const FORMATS_VIDEO: [FormatMedia; 8] = [
    FormatMedia::Mp4,
    FormatMedia::Webm,
    FormatMedia::Mkv,
    FormatMedia::Mov,
    FormatMedia::Gif,
    FormatMedia::Mp3,
    FormatMedia::M4a,
    FormatMedia::Wav,
];
const FORMATS_AUDIO: [FormatMedia; 6] = [
    FormatMedia::Mp3,
    FormatMedia::M4a,
    FormatMedia::Ogg,
    FormatMedia::Opus,
    FormatMedia::Flac,
    FormatMedia::Wav,
];

/// Formats de sortie proposés pour une extension audio ou vidéo (vide si ce n'en est pas une).
pub fn formats_sortie_media(extension: &str) -> Vec<FormatMedia> {
    let extension = extension.to_lowercase();
    let source = FormatMedia::depuis_extension(&extension);
    let formats: &[FormatMedia] = if EXTENSIONS_VIDEO.contains(&extension.as_str()) {
        &FORMATS_VIDEO
    } else if EXTENSIONS_AUDIO.contains(&extension.as_str()) {
        &FORMATS_AUDIO
    } else {
        &[]
    };
    formats.iter().copied().filter(|f| Some(*f) != source).collect()
}

/// Format produit par la compression d'un fichier : son propre format quand c'est possible
/// (les vidéos AVI, WMV… deviennent des MP4). `None` pour l'audio sans perte (WAV, FLAC…),
/// qu'il vaut mieux convertir en MP3 / M4A / OPUS.
pub fn format_compression(extension: &str) -> Option<FormatMedia> {
    let extension = extension.to_lowercase();
    match FormatMedia::depuis_extension(&extension) {
        Some(FormatMedia::Flac | FormatMedia::Wav) => None,
        Some(format) => Some(format),
        None if EXTENSIONS_VIDEO.contains(&extension.as_str()) => Some(FormatMedia::Mp4),
        None => None,
    }
}

// --- Informations sur un fichier ---

/// Informations lues dans la sortie de `ffmpeg -i`.
#[derive(Debug, Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InfoMedia {
    /// Durée en secondes.
    pub duree: Option<f64>,
    pub largeur: Option<u32>,
    pub hauteur: Option<u32>,
    pub images_par_seconde: Option<f64>,
    pub codec_video: Option<String>,
    pub codec_audio: Option<String>,
}

static DUREE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"Duration: (\d+):(\d{2}):(\d{2}(?:\.\d+)?)").unwrap());
static FLUX_VIDEO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"Stream #\S+.*?: Video: (\w+)").unwrap());
static FLUX_AUDIO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"Stream #\S+.*?: Audio: (\w+)").unwrap());
static DIMENSIONS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(\d{2,5})x(\d{2,5})\b").unwrap());
static IMAGES_SECONDE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([\d.]+) (?:fps|tbr)").unwrap());

/// Analyse la sortie d'erreur de `ffmpeg -i fichier` (FFmpeg y décrit le fichier d'entrée).
pub fn lire_infos(texte: &str) -> InfoMedia {
    let mut info = InfoMedia::default();
    for ligne in texte.lines() {
        if let Some(c) = DUREE.captures(ligne) {
            let h: f64 = c[1].parse().unwrap_or(0.0);
            let m: f64 = c[2].parse().unwrap_or(0.0);
            let s: f64 = c[3].parse().unwrap_or(0.0);
            info.duree = Some(h * 3600.0 + m * 60.0 + s);
        }
        // Les pochettes d'album sont des « vidéos » d'une image : on les ignore
        if let (Some(c), None, false) = (FLUX_VIDEO.captures(ligne), &info.codec_video, ligne.contains("attached pic")) {
            info.codec_video = Some(c[1].to_string());
            if let Some(d) = DIMENSIONS.captures(ligne) {
                info.largeur = d[1].parse().ok();
                info.hauteur = d[2].parse().ok();
            }
            info.images_par_seconde = IMAGES_SECONDE.captures(ligne).and_then(|i| i[1].parse().ok());
        }
        if let (Some(c), None) = (FLUX_AUDIO.captures(ligne), &info.codec_audio) {
            info.codec_audio = Some(c[1].to_string());
        }
    }
    info
}

/// Lance `ffmpeg -i` sur le fichier pour lire ses informations.
pub async fn infos(app: &AppHandle, chemin: &Path) -> Result<InfoMedia, String> {
    let sortie = app
        .shell()
        .sidecar("ffmpeg")
        .map_err(|e| tr!("FFmpeg introuvable : {e}", "FFmpeg not found: {e}"))?
        .args([OsString::from("-hide_banner"), "-nostdin".into(), "-i".into(), chemin.into()])
        .output()
        .await
        .map_err(|e| tr!("Impossible de lancer FFmpeg : {e}", "Cannot start FFmpeg: {e}"))?;
    let texte = String::from_utf8_lossy(&sortie.stderr);
    let info = lire_infos(&texte);
    if info.codec_video.is_none() && info.codec_audio.is_none() {
        return Err(tr!("Fichier audio ou vidéo illisible", "Unreadable audio or video file"));
    }
    Ok(info)
}

/// Commande appelée depuis l'interface : `invoke("infos_media", { chemin })`.
#[tauri::command]
pub async fn infos_media(app: AppHandle, chemin: PathBuf) -> Result<InfoMedia, String> {
    infos(&app, &chemin).await
}

// --- Construction de la commande FFmpeg ---

/// Opération demandée par l'interface.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum OperationMedia {
    Convertir {
        format: FormatMedia,
    },
    /// `taux` : réduction de poids voulue, en pourcentage ; `taille_cible` en octets ;
    /// `hauteur_max` en pixels (720 pour du 720p…).
    Compresser {
        taux: u8,
        taille_cible: Option<u64>,
        hauteur_max: Option<u32>,
    },
}

/// Format du fichier produit par l'opération.
pub fn format_produit(operation: OperationMedia, extension_source: &str) -> Option<FormatMedia> {
    match operation {
        OperationMedia::Convertir { format } => Some(format),
        OperationMedia::Compresser { .. } => format_compression(extension_source),
    }
}

/// Débit audio (bits/s) des vidéos converties.
const DEBIT_AUDIO_VIDEO: u64 = 160_000;

/// Filtre de mise à l'échelle : dimensions paires, hauteur limitée si demandé.
fn filtre_echelle(hauteur_max: Option<u32>) -> String {
    match hauteur_max {
        Some(h) => format!("scale=-2:'min(ih,{})':flags=lanczos", h / 2 * 2),
        None => "scale=trunc(iw/2)*2:trunc(ih/2)*2".into(),
    }
}

/// Débit vidéo pour une bonne qualité, d'après la définition et la fluidité (0,1 bit par pixel).
fn debit_video(info: &InfoMedia) -> u64 {
    ((pixels_par_seconde(info) * 0.10) as u64).clamp(150_000, 40_000_000)
}

fn pixels_par_seconde(info: &InfoMedia) -> f64 {
    let (largeur, hauteur) = (info.largeur.unwrap_or(1280) as f64, info.hauteur.unwrap_or(720) as f64);
    largeur * hauteur * info.images_par_seconde.unwrap_or(30.0).clamp(1.0, 60.0)
}

/// Codec vidéo H.264 à un débit donné : OpenH264 (Windows, Linux), ou l'encodeur matériel
/// d'Apple (VideoToolbox) sur macOS, fourni avec le système et sous sa licence.
fn h264(debit: u64) -> Vec<String> {
    let debit = debit.to_string();
    if cfg!(target_os = "macos") {
        ["-c:v", "h264_videotoolbox", "-b:v", &debit, "-pix_fmt", "yuv420p"].map(String::from).to_vec()
    } else {
        ["-c:v", "libopenh264", "-rc_mode", "bitrate", "-b:v", &debit, "-pix_fmt", "yuv420p"]
            .map(String::from)
            .to_vec()
    }
}

/// Codec vidéo VP9 (WebM), soit à qualité constante (`crf`), soit à débit fixe.
fn vp9(crf: Option<u32>, debit: Option<u64>) -> Vec<String> {
    let mut a: Vec<String> = ["-c:v", "libvpx-vp9", "-row-mt", "1", "-deadline", "good", "-cpu-used", "4"]
        .map(String::from)
        .to_vec();
    match (crf, debit) {
        (Some(crf), _) => a.extend(["-crf".into(), crf.to_string(), "-b:v".into(), "0".into()]),
        (None, Some(debit)) => a.extend(["-b:v".into(), debit.to_string()]),
        _ => {}
    }
    a
}

/// Codec audio pour un format, à un débit donné en bits/s (`None` : réglage de qualité par défaut).
fn codec_audio(format: FormatMedia, debit: Option<u64>) -> Vec<String> {
    let avec_debit = |codec: &str, defaut: u64| {
        vec!["-c:a".into(), codec.into(), "-b:a".into(), debit.unwrap_or(defaut).to_string()]
    };
    match (format, debit) {
        // Sans débit imposé, MP3 et Vorbis utilisent leur mode « qualité variable », plus efficace
        (FormatMedia::Mp3, None) => ["-c:a", "libmp3lame", "-q:a", "2"].map(String::from).to_vec(),
        (FormatMedia::Mp3, _) => avec_debit("libmp3lame", 192_000),
        (FormatMedia::Ogg, None) => ["-c:a", "libvorbis", "-q:a", "6"].map(String::from).to_vec(),
        (FormatMedia::Ogg, _) => avec_debit("libvorbis", 160_000),
        (FormatMedia::Opus | FormatMedia::Webm, _) => avec_debit("libopus", 128_000),
        (FormatMedia::Flac, _) => ["-c:a", "flac", "-compression_level", "8"].map(String::from).to_vec(),
        (FormatMedia::Wav, _) => ["-c:a", "pcm_s16le"].map(String::from).to_vec(),
        // MP4, MOV, MKV, M4A : AAC
        _ => avec_debit("aac", 192_000),
    }
}

/// Filtre d'un GIF animé de bonne qualité : palette de couleurs calculée pour la vidéo.
fn filtre_gif(ips: f64, largeur_max: u32, couleurs: u32) -> String {
    format!(
        "fps={ips:.2},scale='min({largeur_max},iw)':-2:flags=lanczos,split[a][b];\
         [a]palettegen=max_colors={couleurs}:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4"
    )
}

/// Vérifie que le fichier contient bien ce que l'on veut produire (du son, ou de l'image).
fn verifier_contenu(format: FormatMedia, info: &InfoMedia) -> Result<(), String> {
    if format.est_audio() && info.codec_audio.is_none() {
        return Err(tr!("Ce fichier ne contient pas de son", "This file has no sound"));
    }
    if !format.est_audio() && info.codec_video.is_none() {
        return Err(tr!("Ce fichier ne contient pas d'image vidéo", "This file has no video track"));
    }
    Ok(())
}

/// Flux gardés : la première vidéo et le premier son (le « ? » rend le son facultatif).
const FLUX_VIDEO_ET_SON: [&str; 4] = ["-map", "0:v:0", "-map", "0:a:0?"];

/// Arguments de FFmpeg pour convertir `source` en `sortie`.
pub fn arguments_conversion(source: &Path, sortie: &Path, format: FormatMedia, info: &InfoMedia) -> Result<Vec<OsString>, String> {
    verifier_contenu(format, info)?;
    let mut a: Vec<String> = Vec::new();
    match format {
        // --- Son seul (conversion audio, ou extraction du son d'une vidéo) ---
        f if f.est_audio() => {
            a.extend(["-map", "0:a:0", "-vn"].map(String::from));
            a.extend(codec_audio(f, None));
        }
        FormatMedia::Gif => {
            a.extend(["-an".into(), "-vf".into(), filtre_gif(12.0, 640, 256), "-loop".into(), "0".into()]);
        }
        FormatMedia::Mkv if info.codec_video.as_deref() != Some("gif") => {
            // Le MKV accepte presque tous les codecs : simple changement de conteneur, sans perte et rapide
            a.extend(["-map", "0:v", "-map", "0:a?", "-map", "0:s?", "-c", "copy"].map(String::from));
        }
        FormatMedia::Mp4 | FormatMedia::Mov
            if info.codec_video.as_deref() == Some("h264")
                && matches!(info.codec_audio.as_deref(), None | Some("aac") | Some("mp3")) =>
        {
            // Déjà en H.264 / AAC (MOV d'appareil photo…) : copie directe, sans perte et quasi instantanée
            a.extend(FLUX_VIDEO_ET_SON.map(String::from));
            a.extend(["-c", "copy"].map(String::from));
            if format == FormatMedia::Mp4 {
                a.extend(["-movflags", "+faststart"].map(String::from));
            }
        }
        FormatMedia::Webm => {
            a.extend(FLUX_VIDEO_ET_SON.map(String::from));
            a.extend(["-vf".into(), filtre_echelle(None)]);
            a.extend(vp9(Some(32), None));
            a.extend(codec_audio(FormatMedia::Webm, None));
        }
        f => {
            // MP4, MOV, MKV : H.264 de bonne qualité + AAC
            a.extend(FLUX_VIDEO_ET_SON.map(String::from));
            a.extend(["-vf".into(), filtre_echelle(None)]);
            a.extend(h264(debit_video(info)));
            a.extend(codec_audio(f, Some(DEBIT_AUDIO_VIDEO)));
            if f != FormatMedia::Mkv {
                a.extend(["-movflags", "+faststart"].map(String::from));
            }
        }
    }
    Ok(ligne_de_commande(source, sortie, a))
}

/// Poids à atteindre, et correction apprise des essais précédents (1 au premier essai).
#[derive(Debug, Clone, Copy)]
pub struct Objectif {
    /// Poids visé, en octets.
    pub cible: u64,
    /// Multiplie le débit (ou la surface d'un GIF) : 0,9 si l'essai précédent était 10 % trop lourd.
    pub correction: f64,
    /// Vrai pour une taille cible imposée : une cible absurde est refusée au lieu d'être approchée.
    pub stricte: bool,
}

/// Arguments de FFmpeg pour compresser `source` en visant le poids demandé.
/// Le débit se déduit de la cible et de la durée ; la définition baisse d'elle-même quand le débit
/// devient trop faible pour elle (une vidéo nette en 480p vaut mieux qu'une bouillie en 1080p).
pub fn arguments_compression(
    source: &Path,
    sortie: &Path,
    format: FormatMedia,
    info: &InfoMedia,
    objectif: Objectif,
    hauteur_max: Option<u32>,
) -> Result<Vec<OsString>, String> {
    verifier_contenu(format, info)?;
    let Objectif { cible, correction, stricte } = objectif;
    // Durée inconnue (rare) : la correction rattrape l'erreur dès le deuxième essai
    let duree = info.duree.filter(|d| *d > 0.0).unwrap_or(60.0);
    let debit_total = cible as f64 * 8.0 / duree;
    let mut a: Vec<String> = Vec::new();

    if format.est_audio() {
        let minimum = if format == FormatMedia::Opus { 12_000.0 } else { 32_000.0 };
        if stricte && debit_total < minimum {
            let duree = duree_lisible(info.duree);
            return Err(tr!("Taille cible trop petite pour {duree} de son", "Target size too small for {duree} of audio"));
        }
        let debit = (debit_total * 0.98 * correction).clamp(minimum, 320_000.0) as u64;
        a.extend(["-map", "0:a:0", "-vn"].map(String::from));
        a.extend(codec_audio(format, Some(debit)));
        if format == FormatMedia::Mp3 {
            // Débit moyen : le MP3 à débit constant n'accepte que quelques valeurs (128, 160, 192…)
            a.extend(["-abr", "1"].map(String::from));
        }
    } else if format == FormatMedia::Gif {
        // Le poids d'un GIF suit la surface et le nombre d'images : on réduit les deux
        let reduction = correction.clamp(0.01, 1.0);
        let ips = (info.images_par_seconde.unwrap_or(15.0).min(25.0) * reduction.powf(0.3)).max(5.0);
        let largeur_source = info.largeur.unwrap_or(640);
        let largeur_max = match (hauteur_max, info.hauteur) {
            (Some(max), Some(h)) if h > max => largeur_source * max / h,
            _ => largeur_source,
        };
        let largeur = ((largeur_max as f64 * reduction.powf(0.35)) as u32).max(32);
        let couleurs = (256.0 * reduction.powf(0.4)).clamp(32.0, 256.0) as u32;
        a.extend(["-an".into(), "-vf".into(), filtre_gif(ips, largeur, couleurs), "-loop".into(), "0".into()]);
    } else {
        let debit_audio = match info.codec_audio {
            Some(_) => (debit_total * 0.12).clamp(48_000.0, 128_000.0),
            None => 0.0,
        };
        if stricte && debit_total * 0.97 - debit_audio < 80_000.0 {
            let (duree_texte, minimum) = (duree_lisible(info.duree), taille_minimale(duree, debit_audio as u64));
            return Err(tr!(
                "Taille cible trop petite pour une vidéo de {duree_texte} : essayez au moins {minimum}",
                "Target size too small for a {duree_texte} video: try at least {minimum}"
            ));
        }
        // 3 % de marge pour l'enveloppe du fichier (conteneur, index)
        let debit = ((debit_total * 0.97 * correction - debit_audio).max(50_000.0) as u64).min(80_000_000);
        a.extend(FLUX_VIDEO_ET_SON.map(String::from));
        a.extend(["-vf".into(), filtre_echelle(hauteur_adaptee(info, format, cible as f64 * 8.0 / duree, hauteur_max))]);
        a.extend(if format == FormatMedia::Webm { vp9(None, Some(debit)) } else { h264(debit) });
        if info.codec_audio.is_some() {
            a.extend(codec_audio(format, Some(debit_audio as u64)));
        }
        if matches!(format, FormatMedia::Mp4 | FormatMedia::Mov) {
            a.extend(["-movflags", "+faststart"].map(String::from));
        }
    }
    Ok(ligne_de_commande(source, sortie, a))
}

/// Hauteur maximale de la vidéo compressée : celle demandée, ou moins si le débit ne permet pas mieux.
fn hauteur_adaptee(info: &InfoMedia, format: FormatMedia, debit: f64, hauteur_max: Option<u32>) -> Option<u32> {
    // Bits par pixel en dessous desquels l'image se dégrade nettement (VP9 est plus efficace)
    let minimum = if format == FormatMedia::Webm { 0.012 } else { 0.025 };
    let hauteur = info.hauteur?;
    let demandee = hauteur.min(hauteur_max.unwrap_or(u32::MAX));
    let pixels = pixels_par_seconde(info) * (demandee as f64 / hauteur as f64).powi(2);
    let reduction = (debit / pixels / minimum).sqrt().min(1.0);
    let adaptee = ((demandee as f64 * reduction) as u32).max(demandee.min(240));
    (adaptee < hauteur).then_some(adaptee)
}

fn ligne_de_commande(source: &Path, sortie: &Path, reglages: Vec<String>) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = ["-hide_banner", "-nostdin", "-y", "-i"].map(OsString::from).to_vec();
    arguments.push(source.into());
    arguments.extend(reglages.into_iter().map(OsString::from));
    // Progression lisible par Allotrope sur la sortie standard
    arguments.extend(["-progress", "pipe:1", "-nostats"].map(OsString::from));
    arguments.push(sortie.into());
    arguments
}

// --- Respect de la cible ---

/// Ce qu'il faut faire après un essai de compression.
#[derive(Debug, PartialEq)]
pub struct Verdict {
    /// Ce résultat est le meilleur obtenu jusqu'ici.
    pub garder: bool,
    /// Correction à appliquer pour un nouvel essai, ou `None` si l'on s'arrête là.
    pub nouvel_essai: Option<f64>,
}

/// Les encodeurs respectent mal le débit demandé : on mesure le fichier obtenu et on corrige.
pub struct Recherche {
    cible: u64,
    correction: f64,
    essais: u32,
    essais_max: u32,
    meilleur: Option<u64>,
}

impl Recherche {
    /// Un résultat jusqu'à 2 % au-dessus de la cible est accepté pour un taux, jamais pour une taille imposée.
    fn plafond(cible: u64, stricte: bool) -> u64 {
        if stricte { cible } else { cible + cible / 50 }
    }

    pub fn new(cible: u64, stricte: bool, format: FormatMedia, poids_source: u64) -> Self {
        let gif = format == FormatMedia::Gif;
        Recherche {
            cible: Self::plafond(cible, stricte),
            // Un GIF se réencode à peu près au même poids : on part directement de la réduction voulue
            correction: if gif { (cible as f64 / poids_source.max(1) as f64).min(1.0) } else { 1.0 },
            essais: 0,
            // Le son et les GIF sont rapides à refaire ; une vidéo peut être longue
            essais_max: if gif { 6 } else if format.est_audio() { 4 } else { 3 },
            meilleur: None,
        }
    }

    pub fn correction(&self) -> f64 {
        self.correction
    }

    pub fn evaluer(&mut self, taille: u64) -> Verdict {
        self.essais += 1;
        let rapport = taille as f64 / self.cible as f64;
        // Le meilleur : le plus gros sous la cible ; à défaut, le plus léger
        let garder = match self.meilleur {
            None => true,
            Some(m) if taille <= self.cible => m > self.cible || taille > m,
            Some(m) => m > self.cible && taille < m,
        };
        if garder {
            self.meilleur = Some(taille);
        }
        // Trop léger de plus de 10 % : on peut rendre de la qualité (une seule fois, au premier essai)
        let trop_leger = rapport < 0.90 && self.essais == 1;
        let nouvel_essai = (self.essais < self.essais_max && (rapport > 1.0 || trop_leger)).then(|| {
            self.correction = (self.correction * 0.97 / rapport).clamp(0.005, 20.0);
            self.correction
        });
        Verdict { garder, nouvel_essai }
    }

    pub fn atteint(&self) -> bool {
        self.meilleur.is_some_and(|m| m <= self.cible)
    }
}

/// « 3 min 12 s », pour les messages.
fn duree_lisible(duree: Option<f64>) -> String {
    let s = duree.unwrap_or(0.0).round() as u64;
    match (s / 60, s % 60) {
        (0, s) => format!("{s} s"),
        (m, 0) => format!("{m} min"),
        (m, s) => format!("{m} min {s} s"),
    }
}

/// Plus petite taille raisonnable d'une vidéo de `duree` secondes (environ 100 kbit/s d'image).
fn taille_minimale(duree: f64, debit_audio: u64) -> String {
    let octets = (100_000 + debit_audio) as f64 * duree / 8.0 / 0.94;
    let unite = if octets >= 1024.0 * 1024.0 { 1024.0 * 1024.0 } else { 1024.0 };
    crate::langue::taille_lisible(((octets / unite).ceil() * unite) as u64)
}

// --- Exécution ---

/// Progression envoyée à l'interface pendant le traitement.
#[derive(Debug, Clone, Serialize)]
pub struct Progression {
    /// De 0 à 100.
    pub pourcentage: f64,
}

/// Résultat renvoyé à l'interface. `chemin` est `None` si la compression n'a rien fait gagner.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultatMedia {
    pub chemin: Option<PathBuf>,
    pub taille: u64,
    /// Faux si le fichier a maigri, mais moins que demandé.
    pub objectif_atteint: bool,
}

/// FFmpeg en cours d'exécution, par fichier source (pour pouvoir l'arrêter).
static PROCESSUS: LazyLock<Mutex<HashMap<PathBuf, CommandChild>>> = LazyLock::new(Default::default);
/// Traitements annulés par l'utilisateur.
static ANNULES: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Default::default);

/// Commande appelée depuis l'interface :
/// `invoke("traiter_media", { source, dossier, operation, progression })`.
/// `progression` est un canal Tauri : chaque message fait avancer la barre de progression.
#[tauri::command]
pub async fn traiter_media(
    app: AppHandle,
    source: PathBuf,
    dossier: PathBuf,
    operation: OperationMedia,
    progression: Channel<Progression>,
) -> Result<ResultatMedia, String> {
    let info = infos(&app, &source).await?;
    let extension = extension_de(&source);
    let format = format_produit(operation, &extension).ok_or_else(|| {
        tr!(
            "Format sans perte (WAV, FLAC…) : convertissez-le plutôt en MP3, M4A ou OPUS pour l'alléger",
            "Lossless format (WAV, FLAC…): convert it to MP3, M4A or OPUS to make it lighter"
        )
    })?;
    let taille_source = std::fs::metadata(&source).map(|m| m.len()).unwrap_or(u64::MAX);
    if let OperationMedia::Compresser { taille_cible: Some(cible), hauteur_max: None, .. } = operation {
        if taille_source <= cible {
            return Ok(ResultatMedia { chemin: None, taille: taille_source, objectif_atteint: true });
        }
    }

    // Nom du fichier produit, réservé tout de suite (jamais d'écrasement), puis rempli par FFmpeg (« -y »)
    let nom = match operation {
        OperationMedia::Compresser { .. } => nom_compresse(&source),
        OperationMedia::Convertir { .. } => nom_sans_extension(&source),
    };
    std::fs::create_dir_all(&dossier).map_err(|e| {
        tr!("Impossible de créer le dossier de destination : {e}", "Cannot create the destination folder: {e}")
    })?;
    let (sortie, fichier) = creer_fichier_libre(&dossier, &nom, format.extension())
        .map_err(|e| tr!("Impossible de créer le fichier de sortie : {e}", "Cannot create the output file: {e}"))?;
    drop(fichier);

    ANNULES.lock().unwrap().remove(&source);
    let resultat = match operation {
        OperationMedia::Convertir { .. } => match arguments_conversion(&source, &sortie, format, &info) {
            Ok(args) => executer(&app, &source, args, info.duree, &progression, (0.0, 100.0)).await.map(|()| true),
            Err(e) => Err(e),
        },
        OperationMedia::Compresser { taux, taille_cible, hauteur_max } => {
            let cible = taille_cible.unwrap_or_else(|| cible_pour_taux(taille_source, taux));
            let stricte = taille_cible.is_some();
            compresser_en_visant(&app, &source, &sortie, format, &info, (cible, stricte), hauteur_max, &progression).await
        }
    };
    let objectif_atteint = match resultat {
        Ok(atteint) => atteint,
        Err(e) => {
            let _ = std::fs::remove_file(&sortie);
            return Err(e);
        }
    };

    let taille = std::fs::metadata(&sortie).map(|m| m.len()).unwrap_or(0);
    // Compression sans réduction de définition demandée : si le fichier n'a pas maigri, on ne le garde pas
    if let OperationMedia::Compresser { hauteur_max, .. } = operation {
        let reduite = matches!((hauteur_max, info.hauteur), (Some(max), Some(h)) if h > max);
        if !reduite && taille >= taille_source {
            let _ = std::fs::remove_file(&sortie);
            return Ok(ResultatMedia { chemin: None, taille: taille_source, objectif_atteint: false });
        }
    }
    let _ = progression.send(Progression { pourcentage: 100.0 });
    Ok(ResultatMedia { chemin: Some(sortie), taille, objectif_atteint })
}

/// Compresse en refaisant l'encodage si le poids obtenu s'écarte de la cible. Le meilleur essai est
/// gardé dans `sortie`. Renvoie vrai si la cible est respectée.
#[allow(clippy::too_many_arguments)]
async fn compresser_en_visant(
    app: &AppHandle,
    source: &Path,
    sortie: &Path,
    format: FormatMedia,
    info: &InfoMedia,
    (cible, stricte): (u64, bool),
    hauteur_max: Option<u32>,
    progression: &Channel<Progression>,
) -> Result<bool, String> {
    let taille_source = std::fs::metadata(source).map(|m| m.len()).unwrap_or(cible);
    let mut recherche = Recherche::new(cible, stricte, format, taille_source);
    // Fichier d'essai, à côté du résultat (même disque : le renommage est immédiat)
    let dossier = sortie.parent().unwrap_or(Path::new("."));
    let (essai, fichier) = creer_fichier_libre(dossier, &format!("{}.essai", nom_sans_extension(sortie)), format.extension())
        .map_err(|e| tr!("Impossible de créer le fichier de sortie : {e}", "Cannot create the output file: {e}"))?;
    drop(fichier);

    // Barre de progression : le premier essai en couvre 70 %, les éventuels suivants se partagent le reste
    let mut bornes = (0.0, 70.0);
    let resultat = loop {
        let objectif = Objectif { cible, correction: recherche.correction(), stricte };
        let args = match arguments_compression(source, &essai, format, info, objectif, hauteur_max) {
            Ok(args) => args,
            Err(e) => break Err(e),
        };
        if let Err(e) = executer(app, source, args, info.duree, progression, bornes).await {
            break Err(e);
        }
        let taille = std::fs::metadata(&essai).map(|m| m.len()).unwrap_or(0);
        let verdict = recherche.evaluer(taille);
        if verdict.garder {
            if let Err(e) = std::fs::rename(&essai, sortie) {
                break Err(tr!("Échec de l'écriture : {e}", "Write failed: {e}"));
            }
        }
        if verdict.nouvel_essai.is_none() {
            break Ok(recherche.atteint());
        }
        bornes = (bornes.1, bornes.1 + (100.0 - bornes.1) * 0.6);
    };
    let _ = std::fs::remove_file(&essai);
    resultat
}

/// Arrête le traitement en cours de `source` (bouton « Annuler »).
#[tauri::command]
pub fn annuler_media(source: PathBuf) {
    ANNULES.lock().unwrap().insert(source.clone());
    if let Some(processus) = PROCESSUS.lock().unwrap().remove(&source) {
        let _ = processus.kill();
    }
}

/// Lance FFmpeg et suit sa progression jusqu'à la fin, ramenée entre les bornes données.
/// « Annulé » est un code lu par l'interface, qui l'affiche dans sa langue : ne pas le traduire.
async fn executer(
    app: &AppHandle,
    cle: &Path,
    arguments: Vec<OsString>,
    duree: Option<f64>,
    progression: &Channel<Progression>,
    (debut, fin): (f64, f64),
) -> Result<(), String> {
    // Annulé entre deux essais
    if ANNULES.lock().unwrap().remove(cle) {
        return Err("Annulé".into());
    }
    let (mut evenements, processus) = app
        .shell()
        .sidecar("ffmpeg")
        .map_err(|e| tr!("FFmpeg introuvable : {e}", "FFmpeg not found: {e}"))?
        .args(arguments)
        .spawn()
        .map_err(|e| tr!("Impossible de lancer FFmpeg : {e}", "Cannot start FFmpeg: {e}"))?;
    PROCESSUS.lock().unwrap().insert(cle.to_path_buf(), processus);

    // Les dernières lignes d'erreur de FFmpeg, pour expliquer un échec
    let mut journal: VecDeque<String> = VecDeque::with_capacity(12);
    let mut code = None;
    while let Some(evenement) = evenements.recv().await {
        match evenement {
            CommandEvent::Stdout(ligne) => {
                if let Some(pourcentage) = lire_progression(&String::from_utf8_lossy(&ligne), duree) {
                    let pourcentage = debut + (fin - debut) * pourcentage / 100.0;
                    let _ = progression.send(Progression { pourcentage });
                }
            }
            CommandEvent::Stderr(ligne) => {
                let ligne = String::from_utf8_lossy(&ligne).trim().to_string();
                if !ligne.is_empty() {
                    if journal.len() == 12 {
                        journal.pop_front();
                    }
                    journal.push_back(ligne);
                }
            }
            CommandEvent::Error(e) => journal.push_back(e),
            CommandEvent::Terminated(fin) => code = fin.code,
            _ => {}
        }
    }

    PROCESSUS.lock().unwrap().remove(cle);
    if ANNULES.lock().unwrap().remove(cle) {
        return Err("Annulé".into());
    }
    match code {
        Some(0) => Ok(()),
        _ => {
            let detail = journal.back().cloned().unwrap_or_else(|| "?".into());
            Err(tr!("FFmpeg a échoué : {detail}", "FFmpeg failed: {detail}"))
        }
    }
}

/// Lit une ligne de progression de FFmpeg (`out_time_us=…`) et la convertit en pourcentage.
pub fn lire_progression(ligne: &str, duree: Option<f64>) -> Option<f64> {
    let microsecondes: f64 = ligne.trim().strip_prefix("out_time_us=")?.parse().ok()?;
    let duree = duree.filter(|d| *d > 0.0)?;
    Some((microsecondes / 1_000_000.0 / duree * 100.0).clamp(0.0, 100.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversion::tests::dossier_test;
    use std::process::Command;

    /// FFmpeg installé par `scripts/telecharger-ffmpeg.mjs`. Les tests qui en ont besoin sont
    /// ignorés (avec un message) s'il est absent.
    fn ffmpeg() -> Option<PathBuf> {
        let nom = if cfg!(windows) { "ffmpeg-x86_64-pc-windows-msvc.exe" } else { "ffmpeg" };
        let chemin = Path::new(env!("CARGO_MANIFEST_DIR")).join("binaries").join(nom);
        if chemin.exists() {
            Some(chemin)
        } else {
            eprintln!("FFmpeg absent : lancez `node scripts/telecharger-ffmpeg.mjs` (test ignoré)");
            None
        }
    }

    /// Lance FFmpeg directement (sans Tauri) et renvoie sa sortie d'erreur.
    fn lancer(ffmpeg: &Path, arguments: &[OsString]) -> (bool, String) {
        let sortie = Command::new(ffmpeg).args(arguments).output().unwrap();
        (sortie.status.success(), String::from_utf8_lossy(&sortie.stderr).into_owned())
    }

    fn infos_directes(ffmpeg: &Path, chemin: &Path) -> InfoMedia {
        let sortie = Command::new(ffmpeg).args(["-hide_banner", "-i"]).arg(chemin).output().unwrap();
        lire_infos(&String::from_utf8_lossy(&sortie.stderr))
    }

    /// Crée une vidéo de test de 2 s (mire + son à 440 Hz), générée par FFmpeg lui-même.
    fn video_test(ffmpeg: &Path, dossier: &Path) -> PathBuf {
        let chemin = dossier.join("mire.mov");
        let (ok, journal) = lancer(
            ffmpeg,
            &[
                "-hide_banner", "-y", "-f", "lavfi", "-i", "testsrc2=duration=2:size=640x360:rate=25", "-f", "lavfi",
                "-i", "sine=frequency=440:duration=2", "-c:v", "libopenh264", "-b:v", "2M", "-c:a", "aac",
            ]
            .map(OsString::from)
            .into_iter()
            .chain([chemin.clone().into()])
            .collect::<Vec<_>>(),
        );
        assert!(ok, "{journal}");
        chemin
    }

    #[test]
    fn lit_les_informations_affichees_par_ffmpeg() {
        let texte = "Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'video.mov':
  Duration: 00:01:23.45, start: 0.000000, bitrate: 5000 kb/s
  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(tv, bt709), 1920x1080 [SAR 1:1 DAR 16:9], 4900 kb/s, 29.97 fps, 29.97 tbr
  Stream #0:1[0x2](und): Audio: aac (LC) (mp4a / 0x6134706D), 48000 Hz, stereo, fltp, 128 kb/s";
        let info = lire_infos(texte);
        assert!((info.duree.unwrap() - 83.45).abs() < 1e-6);
        assert_eq!((info.largeur, info.hauteur), (Some(1920), Some(1080)));
        assert_eq!(info.images_par_seconde, Some(29.97));
        assert_eq!(info.codec_video.as_deref(), Some("h264"));
        assert_eq!(info.codec_audio.as_deref(), Some("aac"));

        // Une pochette d'album n'est pas une vidéo
        let mp3 = "  Duration: 00:03:00.00, start: 0.025057, bitrate: 320 kb/s
  Stream #0:0: Audio: mp3 (mp3float), 44100 Hz, stereo, fltp, 320 kb/s
  Stream #0:1: Video: mjpeg (Baseline), yuvj420p(pc), 500x500, 90k tbr, 90k tbn (attached pic)";
        let info = lire_infos(mp3);
        assert!(info.codec_video.is_none());
        assert_eq!(info.codec_audio.as_deref(), Some("mp3"));
    }

    #[test]
    fn lit_la_progression() {
        assert_eq!(lire_progression("out_time_us=5000000", Some(10.0)), Some(50.0));
        assert_eq!(lire_progression("out_time_us=N/A", Some(10.0)), None);
        assert_eq!(lire_progression("progress=continue", Some(10.0)), None);
    }

    #[test]
    fn propose_les_bons_formats() {
        assert!(formats_sortie_media("MOV").contains(&FormatMedia::Mp4));
        assert!(!formats_sortie_media("mp4").contains(&FormatMedia::Mp4));
        assert!(formats_sortie_media("mp4").contains(&FormatMedia::Mp3));
        assert_eq!(formats_sortie_media("wav").len(), FORMATS_AUDIO.len() - 1);
        assert!(formats_sortie_media("png").is_empty());
        assert_eq!(format_compression("avi"), Some(FormatMedia::Mp4));
        assert_eq!(format_compression("flac"), None);
    }

    #[test]
    fn refuse_une_taille_cible_impossible() {
        let info = InfoMedia {
            duree: Some(600.0),
            largeur: Some(1920),
            hauteur: Some(1080),
            images_par_seconde: Some(30.0),
            codec_video: Some("h264".into()),
            codec_audio: Some("aac".into()),
        };
        let essayer = |stricte| {
            let objectif = Objectif { cible: 1024 * 1024, correction: 1.0, stricte };
            arguments_compression(Path::new("a.mp4"), Path::new("b.mp4"), FormatMedia::Mp4, &info, objectif, None)
        };
        let erreur = essayer(true).unwrap_err();
        assert!(erreur.starts_with("Taille cible trop petite"), "{erreur}");
        // Avec un taux, on fait au mieux
        assert!(essayer(false).is_ok());
        // Débit très faible : la définition baisse d'elle-même ; débit confortable : elle ne change pas
        assert_eq!(hauteur_adaptee(&info, FormatMedia::Mp4, 60_000.0, None), Some(240));
        assert_eq!(hauteur_adaptee(&info, FormatMedia::Mp4, 8_000_000.0, None), None);
        assert_eq!(hauteur_adaptee(&info, FormatMedia::Mp4, 8_000_000.0, Some(720)), Some(720));
    }

    #[test]
    fn corrige_les_essais_trop_lourds() {
        let mut r = Recherche::new(1000, false, FormatMedia::Mp4, 5000);
        // 30 % trop lourd : nouvel essai avec un débit réduit
        let verdict = r.evaluer(1300);
        assert!(verdict.garder && verdict.nouvel_essai.unwrap() < 0.8);
        assert!(!r.atteint());
        // Sous la cible : gardé, terminé
        assert_eq!(r.evaluer(980), Verdict { garder: true, nouvel_essai: None });
        assert!(r.atteint());
    }

    /// Compresse comme `compresser_en_visant`, sans Tauri. Renvoie le poids obtenu.
    fn viser(ffmpeg: &Path, source: &Path, format: FormatMedia, cible: u64, hauteur_max: Option<u32>) -> (PathBuf, u64) {
        let info = infos_directes(ffmpeg, source);
        let taille_source = std::fs::metadata(source).unwrap().len();
        let sortie = source.with_file_name(format!("sortie.{}", format.extension()));
        let mut recherche = Recherche::new(cible, false, format, taille_source);
        loop {
            let essai = source.with_file_name(format!("essai.{}", format.extension()));
            let objectif = Objectif { cible, correction: recherche.correction(), stricte: false };
            let args = arguments_compression(source, &essai, format, &info, objectif, hauteur_max).unwrap();
            let (ok, journal) = lancer(ffmpeg, &args);
            assert!(ok, "{format:?} : {journal}");
            let verdict = recherche.evaluer(std::fs::metadata(&essai).unwrap().len());
            if verdict.garder {
                std::fs::rename(&essai, &sortie).unwrap();
            }
            if verdict.nouvel_essai.is_none() {
                let taille = std::fs::metadata(&sortie).unwrap().len();
                return (sortie, taille);
            }
        }
    }

    #[test]
    fn respecte_le_taux_demande() {
        let Some(ffmpeg) = ffmpeg() else { return };
        // Un fil par format : les encodages sont indépendants
        std::thread::scope(|portee| {
            for format in [FormatMedia::Mp4, FormatMedia::Webm, FormatMedia::Mp3, FormatMedia::M4a, FormatMedia::Opus, FormatMedia::Gif] {
                let ffmpeg = &ffmpeg;
                portee.spawn(move || {
                    let dossier = dossier_test(&format!("media-taux-{}", format.extension()));
                    // Source plus longue et bien remplie, pour que les débits aient un sens
                    let source = dossier.join(format!("source.{}", format.extension()));
                    let mut args: Vec<&str> = vec!["-hide_banner", "-y", "-f", "lavfi", "-i"];
                    if format.est_audio() {
                        args.extend(["anoisesrc=duration=20:color=pink:amplitude=0.4", "-ac", "2", "-b:a", "256k"]);
                    } else if format == FormatMedia::Gif {
                        args.extend(["testsrc2=duration=3:size=480x270:rate=15"]);
                    } else {
                        args.extend(["testsrc2=duration=3:size=640x360:rate=25,noise=alls=12:allf=t", "-b:v", "3M"]);
                    }
                    let mut args: Vec<OsString> = args.into_iter().map(OsString::from).collect();
                    args.push(source.clone().into());
                    let (ok, journal) = lancer(ffmpeg, &args);
                    assert!(ok, "{journal}");
                    let taille = std::fs::metadata(&source).unwrap().len();
                    for taux in [30u8, 60] {
                        let (_, obtenue) = viser(ffmpeg, &source, format, cible_pour_taux(taille, taux), None);
                        let obtenu = 100.0 * (1.0 - obtenue as f64 / taille as f64);
                        println!("{format:?} : {taux} % demandés, {obtenu:.1} % obtenus");
                        assert!((obtenu - taux as f64).abs() < 12.0 && obtenu > taux as f64 - 3.0,
                            "{format:?} : {taux} % demandés, {obtenu:.1} % obtenus");
                    }
                    std::fs::remove_dir_all(&dossier).unwrap();
                });
            }
        });
    }

    #[test]
    fn convertit_vers_chaque_format() {
        let Some(ffmpeg) = ffmpeg() else { return };
        let dossier = dossier_test("media-formats");
        let source = video_test(&ffmpeg, &dossier);
        let info = infos_directes(&ffmpeg, &source);
        assert_eq!(info.codec_audio.as_deref(), Some("aac"));

        for format in FORMATS_VIDEO.into_iter().filter(|f| *f != FormatMedia::Mov) {
            let sortie = dossier.join(format!("sortie.{}", format.extension()));
            let args = arguments_conversion(&source, &sortie, format, &info).unwrap();
            let (ok, journal) = lancer(&ffmpeg, &args);
            assert!(ok, "{format:?} : {journal}");
            let produit = infos_directes(&ffmpeg, &sortie);
            assert!(produit.duree.unwrap_or(0.0) > 1.5, "{format:?} : durée {:?}", produit.duree);
            assert_eq!(produit.codec_video.is_some(), !format.est_audio(), "{format:?}");
        }
        std::fs::remove_dir_all(&dossier).unwrap();
    }

    #[test]
    fn compresse_une_video_sous_une_taille_cible() {
        let Some(ffmpeg) = ffmpeg() else { return };
        let dossier = dossier_test("media-compression");
        let source = video_test(&ffmpeg, &dossier);
        let cible = 150 * 1024;
        let (sortie, taille) = viser(&ffmpeg, &source, FormatMedia::Mov, cible, Some(240));
        assert!(taille <= cible * 102 / 100, "{taille} octets pour une cible de {cible}");
        assert_eq!(infos_directes(&ffmpeg, &sortie).hauteur, Some(240));
        std::fs::remove_dir_all(&dossier).unwrap();
    }

    #[test]
    fn compresse_un_fichier_audio() {
        let Some(ffmpeg) = ffmpeg() else { return };
        let dossier = dossier_test("media-audio");
        let source = video_test(&ffmpeg, &dossier);

        // D'abord extraire le son en MP3 à 320 kbit/s (comme un fichier de bonne qualité), puis le compresser fortement
        let mp3 = dossier.join("son.mp3");
        let extraction: Vec<OsString> = ["-hide_banner", "-y", "-i"]
            .map(OsString::from)
            .into_iter()
            .chain([source.clone().into()])
            .chain(["-vn", "-c:a", "libmp3lame", "-b:a", "320k"].map(OsString::from))
            .chain([mp3.clone().into()])
            .collect();
        assert!(lancer(&ffmpeg, &extraction).0);
        let poids = std::fs::metadata(&mp3).unwrap().len();
        let (_, leger) = viser(&ffmpeg, &mp3, FormatMedia::Mp3, cible_pour_taux(poids, 80), None);
        assert!(leger < poids / 3, "{leger} octets pour {poids} au départ");
        std::fs::remove_dir_all(&dossier).unwrap();
    }
}
