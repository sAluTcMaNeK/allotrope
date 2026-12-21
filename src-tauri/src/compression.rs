//! Compression d'images : réduit le poids en gardant le format d'origine (JPEG, PNG, WebP).
//! Deux façons de régler : un taux de compression, ou une taille de fichier cible.
//!
//! Le taux est une **réduction de poids** : 40 % donne un fichier environ 40 % plus léger. Il est donc
//! ramené à une taille cible, et les deux réglages suivent le même chemin : on garde la meilleure
//! qualité qui tient dans la cible, puis on réduit les dimensions seulement si cela ne suffit pas.

use crate::conversion::{encoder, enregistrer, extension_de, lire, nom_sans_extension, FormatImage};
use crate::langue::taille_lisible;
use crate::tr;
use image::imageops::FilterType;
use image::{DynamicImage, RgbaImage};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Format compressible correspondant à une extension : seuls JPEG, PNG et WebP ont un sens ici.
fn format_compressible(extension: &str) -> Option<FormatImage> {
    FormatImage::depuis_extension(&extension.to_lowercase())
        .filter(|f| matches!(f, FormatImage::Jpeg | FormatImage::Png | FormatImage::Webp))
}

/// Vrai si un fichier de cette extension peut être compressé.
pub fn compressible(extension: &str) -> bool {
    format_compressible(extension).is_some()
}

/// Résultat renvoyé à l'interface.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultatCompression {
    /// `None` si l'image était déjà optimisée (ou déjà sous la taille cible) : aucun fichier n'est créé.
    pub chemin: Option<PathBuf>,
    pub taille: u64,
    /// Faux si le fichier a maigri, mais moins que demandé.
    pub objectif_atteint: bool,
}

/// Taille à atteindre pour un taux de compression : 40 % sur 10 Mo → 6 Mo.
pub(crate) fn cible_pour_taux(taille: u64, taux: u8) -> u64 {
    (taille as f64 * (100 - taux.clamp(1, 99)) as f64 / 100.0) as u64
}

/// Commande appelée depuis l'interface :
/// `invoke("compresser_image", { source, dossier, taux, tailleCible, tailleMax })`.
#[tauri::command]
pub async fn compresser_image(
    source: PathBuf,
    dossier: PathBuf,
    taux: u8,
    taille_cible: Option<u64>,
    taille_max: Option<u32>,
) -> Result<ResultatCompression, String> {
    tauri::async_runtime::spawn_blocking(move || {
        compresser(&source, &dossier, taux, taille_cible, taille_max)
    })
    .await
    .map_err(|e| tr!("La compression a été interrompue : {e}", "Compression was interrupted: {e}"))?
}

/// Compresse `source` dans `dossier` sous le nom « nom (compressé).ext ».
/// - `taux` : réduction de poids voulue, en pourcentage, quand il n'y a pas de taille cible ;
/// - `taille_cible` : poids maximal visé, en octets ;
/// - `taille_max` : limite le plus grand côté de l'image, en pixels.
pub fn compresser(
    source: &Path,
    dossier: &Path,
    taux: u8,
    taille_cible: Option<u64>,
    taille_max: Option<u32>,
) -> Result<ResultatCompression, String> {
    let extension = extension_de(source);
    let format = format_compressible(&extension)
        .ok_or_else(|| tr!("Ce format ne peut pas encore être compressé", "This format cannot be compressed yet"))?;

    let originaux =
        std::fs::read(source).map_err(|e| tr!("Impossible d'ouvrir le fichier : {e}", "Cannot open the file: {e}"))?;
    let taille_originale = originaux.len() as u64;
    let mut image = lire(&originaux, &extension)?;

    let redimensionnee = match taille_max {
        Some(max) if image.width() > max || image.height() > max => {
            // `resize` conserve les proportions ; Lanczos3 donne le rendu le plus net
            image = image.resize(max, max, FilterType::Lanczos3);
            true
        }
        _ => false,
    };
    if !redimensionnee && taille_cible.is_some_and(|cible| taille_originale <= cible) {
        return Ok(ResultatCompression { chemin: None, taille: taille_originale, objectif_atteint: true });
    }

    let cible = taille_cible.unwrap_or_else(|| cible_pour_taux(taille_originale, taux));
    let (octets, objectif_atteint) = match format {
        // Sans redimensionnement, le PNG d'origine peut être optimisé tel quel (aucune perte)
        FormatImage::Png => png_sous(&image, (!redimensionnee).then_some(originaux.as_slice()), cible)?,
        _ => avec_perte_sous(&image, format, cible)?,
    };
    let taille = octets.len() as u64;
    if !objectif_atteint && taille_cible.is_some() {
        let (voulue, obtenue) = (taille_lisible(cible), taille_lisible(taille));
        return Err(tr!(
            "Impossible d'atteindre {voulue} : le plus petit résultat obtenu pèse {obtenue}",
            "Cannot reach {voulue}: the smallest result is {obtenue}"
        ));
    }
    // Si l'on ne gagne rien, on ne crée pas de fichier plus lourd que l'original
    if !redimensionnee && taille >= taille_originale {
        return Ok(ResultatCompression { chemin: None, taille: taille_originale, objectif_atteint });
    }

    let nom = nom_compresse(source);
    let chemin = enregistrer(dossier, &nom, format.extension(), &octets)?;
    Ok(ResultatCompression { chemin: Some(chemin), taille, objectif_atteint })
}

/// Nom du fichier produit : « photo (compressé) ».
pub(crate) fn nom_compresse(source: &Path) -> String {
    let nom = nom_sans_extension(source);
    tr!("{nom} (compressé)", "{nom} (compressed)")
}

// --- JPEG et WebP : la qualité règle le poids ---

/// Qualité en dessous de laquelle les défauts sautent aux yeux : réduire les dimensions donne alors
/// une image plus agréable, à poids égal.
pub(crate) const QUALITE_CONFORT: u8 = 35;
const QUALITE_MAX: u8 = 98;
const QUALITE_MIN: u8 = 5;

/// Cherche l'image la plus fidèle qui tienne dans `cible` octets. Le booléen dit si elle y tient.
fn avec_perte_sous(image: &DynamicImage, format: FormatImage, cible: u64) -> Result<(Vec<u8>, bool), String> {
    let mut reduite: Option<DynamicImage> = None;
    for _ in 0..12 {
        let courante = reduite.as_ref().unwrap_or(image);
        let plancher = encoder(courante, format, QUALITE_CONFORT)?;
        if plancher.len() as u64 <= cible {
            return Ok((meilleure_qualite_sous(courante, format, cible, plancher)?, true));
        }
        match reduire(image, courante, cible, plancher.len() as u64) {
            Some(plus_petite) => reduite = Some(plus_petite),
            None => break,
        }
    }
    let octets = encoder(reduite.as_ref().unwrap_or(image), format, QUALITE_MIN)?;
    let atteint = octets.len() as u64 <= cible;
    Ok((octets, atteint))
}

/// Par dichotomie, la qualité la plus haute dont le résultat tient dans `cible`.
/// `plancher` est le résultat, déjà acceptable, à la qualité `QUALITE_CONFORT`.
fn meilleure_qualite_sous(
    image: &DynamicImage,
    format: FormatImage,
    cible: u64,
    plancher: Vec<u8>,
) -> Result<Vec<u8>, String> {
    let (mut bas, mut haut) = (QUALITE_CONFORT + 1, QUALITE_MAX);
    let mut meilleur = plancher;
    while bas <= haut {
        let milieu = (bas + haut) / 2;
        let octets = encoder(image, format, milieu)?;
        if octets.len() as u64 <= cible {
            meilleur = octets;
            bas = milieu + 1;
        } else {
            haut = milieu - 1;
        }
    }
    Ok(meilleur)
}

/// Réduit les dimensions pour se rapprocher de la cible : le poids suit à peu près la surface.
/// Repart toujours de l'image d'origine, pour ne pas la rendre floue à force de réductions.
fn reduire(origine: &DynamicImage, courante: &DynamicImage, cible: u64, poids: u64) -> Option<DynamicImage> {
    let echelle = (cible as f64 / poids as f64).sqrt().clamp(0.4, 0.95);
    let cote = |c: u32| (c as f64 * echelle) as u32;
    let (largeur, hauteur) = (cote(courante.width()), cote(courante.height()));
    (largeur >= 16 && hauteur >= 16).then(|| origine.resize(largeur, hauteur, FilterType::Lanczos3))
}

// --- PNG : sans perte si possible, sinon moins de couleurs ---

/// Façons de simplifier les couleurs d'un PNG, de la plus discrète à la plus forte.
#[derive(Debug, Clone, Copy)]
enum Simplification {
    /// Nombre de nuances gardées par canal (256 à l'origine) : invisible à 128, discret à 32.
    Nuances(u16),
    /// Palette de couleurs calculée pour l'image, avec ou sans tramage (points qui adoucissent les dégradés).
    Palette { couleurs: usize, tramage: bool },
}

const SIMPLIFICATIONS: [Simplification; 7] = [
    Simplification::Nuances(128),
    Simplification::Nuances(64),
    Simplification::Nuances(32),
    Simplification::Palette { couleurs: 256, tramage: true },
    Simplification::Palette { couleurs: 256, tramage: false },
    Simplification::Palette { couleurs: 128, tramage: false },
    Simplification::Palette { couleurs: 64, tramage: false },
];

/// Cherche le PNG le plus fidèle qui tienne dans `cible` octets. Le booléen dit s'il y tient.
fn png_sous(image: &DynamicImage, d_origine: Option<&[u8]>, cible: u64) -> Result<(Vec<u8>, bool), String> {
    let sans_perte = match d_origine {
        Some(png) => optimiser_png(png, 3)?,
        None => optimiser_png(&encoder(image, FormatImage::Png, 100)?, 2)?,
    };
    if sans_perte.len() as u64 <= cible {
        return Ok((sans_perte, true));
    }
    // Un PNG animé perdrait son animation en étant réencodé : on s'arrête à l'optimisation sans perte
    if d_origine.is_some_and(est_anime) {
        return Ok((sans_perte, false));
    }

    let rgba = image.to_rgba8();
    let (mut bas, mut haut) = (0, SIMPLIFICATIONS.len());
    let mut meilleur = None;
    let mut poids_minimal = sans_perte.len() as u64;
    while bas < haut {
        let milieu = (bas + haut) / 2;
        let png = simplifier(&rgba, SIMPLIFICATIONS[milieu])?;
        poids_minimal = poids_minimal.min(png.len() as u64);
        if png.len() as u64 <= cible {
            meilleur = Some(png);
            haut = milieu;
        } else {
            bas = milieu + 1;
        }
    }
    if let Some(png) = meilleur {
        return Ok((png, true));
    }

    // Même avec 64 couleurs, c'est trop lourd : on réduit aussi les dimensions
    let mut plus_petit = sans_perte;
    let mut courante = image.clone();
    for _ in 0..12 {
        match reduire(image, &courante, cible, poids_minimal) {
            Some(reduite) => courante = reduite,
            None => break,
        }
        let png = simplifier(&courante.to_rgba8(), Simplification::Palette { couleurs: 128, tramage: false })?;
        poids_minimal = png.len() as u64;
        if poids_minimal < plus_petit.len() as u64 {
            plus_petit = png;
        }
        if poids_minimal <= cible {
            return Ok((plus_petit, true));
        }
    }
    Ok((plus_petit, false))
}

/// Vrai pour un PNG animé (bloc « acTL » placé avant les données de l'image).
fn est_anime(png: &[u8]) -> bool {
    let fin = png.windows(4).position(|b| b == b"IDAT").unwrap_or(png.len());
    png[..fin].windows(4).any(|b| b == b"acTL")
}

/// Optimise un PNG sans perte avec oxipng. `effort` va de 0 (rapide) à 6 (le plus poussé).
fn optimiser_png(png: &[u8], effort: u8) -> Result<Vec<u8>, String> {
    let mut options = oxipng::Options::from_preset(effort.min(6));
    // Retire les métadonnées superflues, en gardant celles qui affectent le rendu (profil couleur)
    options.strip = oxipng::StripChunks::Safe;
    oxipng::optimize_from_memory(png, &options)
        .map_err(|e| tr!("Échec de l'optimisation PNG : {e}", "PNG optimization failed: {e}"))
}

/// Réencode l'image en PNG avec moins de couleurs.
fn simplifier(rgba: &RgbaImage, simplification: Simplification) -> Result<Vec<u8>, String> {
    let png = match simplification {
        Simplification::Nuances(nuances) => {
            let pas = (nuances - 1) as f32;
            // Table de correspondance : le noir et le blanc purs sont toujours préservés
            let table: Vec<u8> =
                (0..256).map(|v| ((v as f32 * pas / 255.0).round() * 255.0 / pas).round() as u8).collect();
            let mut image = rgba.clone();
            for pixel in image.pixels_mut() {
                for canal in 0..3 {
                    // La couleur d'un pixel invisible ne compte pas : du noir se compresse mieux
                    pixel[canal] = if pixel[3] == 0 { 0 } else { table[pixel[canal] as usize] };
                }
            }
            let image = DynamicImage::ImageRgba8(image);
            let image = if rgba.pixels().all(|p| p[3] == 255) { DynamicImage::ImageRgb8(image.to_rgb8()) } else { image };
            encoder(&image, FormatImage::Png, 100)?
        }
        Simplification::Palette { couleurs, tramage } => {
            // Un pixel sur dix suffit pour choisir les couleurs (tous, pour une petite image)
            let echantillon = if rgba.width() * rgba.height() > 100_000 { 10 } else { 1 };
            let palette = color_quant::NeuQuant::new(echantillon, couleurs, rgba.as_raw());
            let mut image = rgba.clone();
            if tramage {
                image::imageops::dither(&mut image, &Couleurs(&palette));
            }
            png_a_palette(&image, &palette)?
        }
    };
    optimiser_png(&png, 2)
}

/// Adapte la palette de `color_quant` au tramage de la crate `image`.
struct Couleurs<'a>(&'a color_quant::NeuQuant);

impl image::imageops::ColorMap for Couleurs<'_> {
    type Color = image::Rgba<u8>;

    fn index_of(&self, couleur: &Self::Color) -> usize {
        self.0.index_of(&couleur.0)
    }

    fn map_color(&self, couleur: &mut Self::Color) {
        self.0.map_pixel(&mut couleur.0);
    }
}

/// Écrit un PNG « indexé » : une table de couleurs, puis un numéro de couleur par pixel.
fn png_a_palette(image: &RgbaImage, palette: &color_quant::NeuQuant) -> Result<Vec<u8>, String> {
    let echec = |e: png::EncodingError| tr!("Échec de l'encodage : {e}", "Encoding failed: {e}");
    let indices: Vec<u8> = image.pixels().map(|p| palette.index_of(&p.0) as u8).collect();
    let table = palette.color_map_rgba();
    let mut octets = Vec::new();
    let mut encodeur = png::Encoder::new(&mut octets, image.width(), image.height());
    encodeur.set_color(png::ColorType::Indexed);
    encodeur.set_depth(png::BitDepth::Eight);
    encodeur.set_palette(table.chunks(4).flat_map(|c| [c[0], c[1], c[2]]).collect::<Vec<u8>>());
    encodeur.set_trns(table.chunks(4).map(|c| c[3]).collect::<Vec<u8>>());
    let mut ecrivain = encodeur.write_header().map_err(echec)?;
    ecrivain.write_image_data(&indices).map_err(echec)?;
    ecrivain.finish().map_err(echec)?;
    Ok(octets)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversion::tests::dossier_test;
    use image::{Rgb, RgbImage};

    /// Image avec un motif détaillé (difficile à compresser).
    fn motif(largeur: u32, hauteur: u32) -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_fn(largeur, hauteur, |x, y| {
            Rgb([(x * 7 + y * 3) as u8, (x ^ y) as u8, (x * y) as u8])
        }))
    }

    fn ecrire(dossier: &Path, nom: &str, image: &DynamicImage, format: FormatImage, qualite: u8) -> PathBuf {
        let chemin = dossier.join(nom);
        std::fs::write(&chemin, encoder(image, format, qualite).unwrap()).unwrap();
        chemin
    }

    #[test]
    fn reconnait_les_formats_compressibles() {
        assert!(compressible("JPG"));
        assert!(compressible("png"));
        assert!(compressible("webp"));
        assert!(!compressible("bmp"));
        assert!(!compressible("mp4"));
    }

    #[test]
    fn convertit_le_taux_en_taille() {
        assert_eq!(cible_pour_taux(1000, 40), 600);
        assert_eq!(cible_pour_taux(1000, 95), 50);
    }

    /// Fausse photo : dégradés, formes et grain, plus proche d'une vraie image que `motif`.
    fn photo(largeur: u32, hauteur: u32) -> DynamicImage {
        let mut graine = 12345u32;
        DynamicImage::ImageRgb8(RgbImage::from_fn(largeur, hauteur, |x, y| {
            graine = graine.wrapping_mul(1664525).wrapping_add(1013904223);
            let grain = (graine >> 28) as f32;
            let (fx, fy) = (x as f32 / 40.0, y as f32 / 30.0);
            let v = |p: f32| (110.0 + 70.0 * (fx + p).sin() + 50.0 * (fy * 1.3 + p).cos() + grain) as u8;
            Rgb([v(0.0), v(1.0), v(2.5)])
        }))
    }

    #[test]
    fn respecte_le_taux_demande() {
        let dossier = dossier_test("compression-respect");
        for (nom, format, qualite) in [
            ("photo.jpg", FormatImage::Jpeg, 90),
            ("photo.webp", FormatImage::Webp, 90),
            ("photo.png", FormatImage::Png, 100),
        ] {
            let source = ecrire(&dossier, nom, &photo(900, 600), format, qualite);
            let taille = std::fs::metadata(&source).unwrap().len() as f64;
            for taux in [20u8, 50, 80, 95] {
                let res = compresser(&source, &dossier, taux, None, None).unwrap();
                let obtenu = 100.0 * (1.0 - res.taille as f64 / taille);
                assert!(res.objectif_atteint, "{nom} à {taux} %");
                assert!(obtenu >= taux as f64 - 0.1, "{nom} : {taux} % demandés, {obtenu:.1} % obtenus");
                // Le PNG avance par paliers de couleurs : il peut maigrir davantage que demandé
                let marge = if format == FormatImage::Png { 30.0 } else { 6.0 };
                assert!(obtenu <= taux as f64 + marge, "{nom} : {taux} % demandés, {obtenu:.1} % obtenus");
            }
        }
        std::fs::remove_dir_all(&dossier).unwrap();
    }

    #[test]
    fn garde_la_transparence_d_un_png_simplifie() {
        let dossier = dossier_test("compression-transparence");
        let mut image = photo(300, 200).to_rgba8();
        for (x, _, p) in image.enumerate_pixels_mut() {
            if x < 100 {
                p[3] = 0;
            }
        }
        let source = ecrire(&dossier, "logo.png", &DynamicImage::ImageRgba8(image), FormatImage::Png, 100);
        let res = compresser(&source, &dossier, 70, None, None).unwrap();
        let relue = image::open(res.chemin.unwrap()).unwrap().to_rgba8();
        assert_eq!(relue.get_pixel(2, 2)[3], 0);
        assert_eq!(relue.get_pixel(relue.width() - 2, 2)[3], 255);
        std::fs::remove_dir_all(&dossier).unwrap();
    }

    #[test]
    fn compresse_un_jpeg_au_taux() {
        let dossier = dossier_test("compression-jpeg");
        let source = ecrire(&dossier, "photo.jpg", &motif(256, 128), FormatImage::Jpeg, 100);
        let taille_source = std::fs::metadata(&source).unwrap().len();

        let res = compresser(&source, &dossier, 40, None, None).unwrap();
        let chemin = res.chemin.expect("un fichier compressé devrait être créé");
        assert_eq!(chemin.file_name().unwrap(), "photo (compressé).jpg");
        assert!(res.taille < taille_source, "{} devrait être < {taille_source}", res.taille);
        std::fs::remove_dir_all(&dossier).unwrap();
    }

    #[test]
    fn atteint_une_taille_cible() {
        let dossier = dossier_test("compression-cible");
        for (nom, format) in [("photo.jpg", FormatImage::Jpeg), ("photo.webp", FormatImage::Webp), ("photo.png", FormatImage::Png)] {
            let source = ecrire(&dossier, nom, &motif(400, 300), format, 100);
            let cible = std::fs::metadata(&source).unwrap().len() / 3;

            let res = compresser(&source, &dossier, 0, Some(cible), None).unwrap();
            assert!(res.chemin.is_some(), "{nom} : un fichier devrait être créé");
            assert!(res.taille <= cible, "{nom} : {} devrait être ≤ {cible}", res.taille);
        }
        std::fs::remove_dir_all(&dossier).unwrap();
    }

    #[test]
    fn signale_une_taille_cible_impossible() {
        let dossier = dossier_test("compression-impossible");
        let source = ecrire(&dossier, "photo.jpg", &motif(200, 200), FormatImage::Jpeg, 100);
        let erreur = compresser(&source, &dossier, 0, Some(10), None).unwrap_err();
        assert!(erreur.starts_with("Impossible d'atteindre"), "{erreur}");
        std::fs::remove_dir_all(&dossier).unwrap();
    }

    #[test]
    fn deja_sous_la_taille_cible() {
        let dossier = dossier_test("compression-deja-cible");
        let source = ecrire(&dossier, "petit.jpg", &motif(32, 32), FormatImage::Jpeg, 50);
        let res = compresser(&source, &dossier, 0, Some(10 * 1024 * 1024), None).unwrap();
        assert!(res.chemin.is_none());
        std::fs::remove_dir_all(&dossier).unwrap();
    }

    #[test]
    fn redimensionne_en_gardant_les_proportions() {
        let dossier = dossier_test("compression-taille");
        let source = ecrire(&dossier, "grand.png", &motif(400, 200), FormatImage::Png, 100);

        let res = compresser(&source, &dossier, 50, None, Some(100)).unwrap();
        let relue = image::open(res.chemin.unwrap()).unwrap();
        assert_eq!((relue.width(), relue.height()), (100, 50));
        std::fs::remove_dir_all(&dossier).unwrap();
    }

    #[test]
    fn ne_cree_pas_de_fichier_plus_lourd() {
        let dossier = dossier_test("compression-optimal");
        // Une image minuscule ne peut plus être réduite : aucun fichier n'est créé
        let source = ecrire(&dossier, "minuscule.jpg", &motif(8, 8), FormatImage::Jpeg, 5);

        let res = compresser(&source, &dossier, 50, None, None).unwrap();
        assert!(res.chemin.is_none());
        assert!(!res.objectif_atteint);
        assert_eq!(std::fs::read_dir(&dossier).unwrap().count(), 1, "aucun fichier ne doit être ajouté");
        std::fs::remove_dir_all(&dossier).unwrap();
    }
}
