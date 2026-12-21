//! Écriture d'un document Word (DOCX) à partir de la structure reconstituée par l'interface.
//!
//! Un DOCX est une archive ZIP de fichiers XML (norme OOXML). On n'écrit que le nécessaire :
//! le texte (`document.xml`), les styles, les puces, l'en-tête, le pied de page et les images.
//! Unités de Word : le « twip » (1/20 de point) pour les distances, le demi-point pour la taille des
//! caractères, et l'EMU (12 700 par point) pour les images.

use crate::tr;
use base64::Engine;
use serde::Deserialize;
use std::fmt::Write as _;
use std::io::{Cursor, Write};

/// Document reconstitué (miroir de `DocumentReconstruit`, reconstruction.ts). Distances en points.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentReconstruit {
    /// Taille du texte courant, en points.
    pub taille_courante: f64,
    pub police: String,
    pub sections: Vec<Section>,
    pub en_tete: Vec<Paragraphe>,
    pub pied: Vec<Paragraphe>,
}

/// Pages consécutives de mêmes dimensions.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    pub largeur: f64,
    pub hauteur: f64,
    pub marges: Marges,
    pub blocs: Vec<Bloc>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Marges {
    pub haut: f64,
    pub bas: f64,
    pub gauche: f64,
    pub droite: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Bloc {
    Paragraphe(Paragraphe),
    Tableau(Tableau),
    Image(ImageDocument),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Alignement {
    #[default]
    Gauche,
    Centre,
    Droite,
    Justifie,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Paragraphe {
    pub alignement: Alignement,
    /// Retrait à gauche, et décalage de la première ligne (négatif pour une liste).
    pub retrait: f64,
    pub premiere_ligne: f64,
    /// Espace au-dessus du paragraphe.
    pub avant: f64,
    /// Distance entre deux lignes (0 : simple interligne).
    pub interligne: f64,
    /// Niveau de titre (1 à 3), ou 0 pour du texte.
    pub titre: u8,
    pub puce: bool,
    pub saut_de_page: bool,
    /// Taquets de tabulation, pour les textes alignés en colonnes.
    pub taquets: Vec<f64>,
    pub morceaux: Vec<Morceau>,
}

/// Portion de texte de même apparence.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Morceau {
    pub texte: String,
    pub police: String,
    pub taille: f64,
    pub gras: bool,
    pub italique: bool,
    pub souligne: bool,
    /// Remplacé par le numéro de la page (en-tête et pied de page).
    pub numero_page: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tableau {
    pub retrait: f64,
    /// Largeur de chaque colonne.
    pub colonnes: Vec<f64>,
    pub lignes: Vec<Ligne>,
    #[serde(default)]
    pub saut_de_page: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Ligne {
    pub hauteur: f64,
    pub cellules: Vec<Cellule>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cellule {
    /// Nombre de colonnes occupées.
    pub etendue: usize,
    /// Fusion verticale : « debut », « suite » ou absente.
    #[serde(default)]
    pub fusion: Option<String>,
    pub paragraphes: Vec<Paragraphe>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageDocument {
    /// Fichier PNG ou JPEG, en base64.
    pub donnees: String,
    pub largeur: f64,
    pub hauteur: f64,
    pub alignement: Alignement,
    pub retrait: f64,
    pub avant: f64,
    #[serde(default)]
    pub saut_de_page: bool,
}

// --- Outils ---

/// Texte sans danger dans du XML : caractères réservés remplacés, caractères de contrôle retirés.
fn xml(texte: &str) -> String {
    let mut sortie = String::with_capacity(texte.len());
    for c in texte.chars() {
        match c {
            '&' => sortie.push_str("&amp;"),
            '<' => sortie.push_str("&lt;"),
            '>' => sortie.push_str("&gt;"),
            '"' => sortie.push_str("&quot;"),
            c if (c as u32) < 0x20 || matches!(c, '\u{FFFE}' | '\u{FFFF}') => {}
            c => sortie.push(c),
        }
    }
    sortie
}

/// Points → twips. Borné : une valeur aberrante rendrait le document illisible pour Word.
fn twips(points: f64) -> i64 {
    if points.is_finite() { (points * 20.0).round().clamp(-31_680.0, 31_680.0) as i64 } else { 0 }
}

fn emu(points: f64) -> i64 {
    if points.is_finite() { (points.clamp(1.0, 1584.0) * 12_700.0).round() as i64 } else { 12_700 }
}

fn alignement(a: Alignement) -> &'static str {
    match a {
        Alignement::Gauche => "left",
        Alignement::Centre => "center",
        Alignement::Droite => "right",
        Alignement::Justifie => "both",
    }
}

const ESPACES: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture""#;
const ENTETE_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;

struct Redacteur<'a> {
    document: &'a DocumentReconstruit,
    /// Images rencontrées : extension et contenu.
    images: Vec<(&'static str, Vec<u8>)>,
}

impl Redacteur<'_> {
    fn morceau(&self, x: &mut String, m: &Morceau) {
        x.push_str("<w:r><w:rPr>");
        if !m.police.is_empty() && m.police != self.document.police {
            let p = xml(&m.police);
            let _ = write!(x, r#"<w:rFonts w:ascii="{p}" w:hAnsi="{p}" w:cs="{p}"/>"#);
        }
        if m.gras {
            x.push_str("<w:b/>");
        }
        if m.italique {
            x.push_str("<w:i/>");
        }
        if m.taille > 0.0 {
            let _ = write!(x, r#"<w:sz w:val="{0}"/><w:szCs w:val="{0}"/>"#, (m.taille.clamp(1.0, 800.0) * 2.0).round());
        }
        if m.souligne {
            x.push_str(r#"<w:u w:val="single"/>"#);
        }
        x.push_str("</w:rPr>");
        if m.numero_page {
            x.push_str(r#"<w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> PAGE </w:instrText></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#);
            return;
        }
        for (i, partie) in m.texte.split('\t').enumerate() {
            if i > 0 {
                x.push_str("<w:tab/>");
            }
            if !partie.is_empty() {
                let _ = write!(x, r#"<w:t xml:space="preserve">{}</w:t>"#, xml(partie));
            }
        }
        x.push_str("</w:r>");
    }

    /// `section` : propriétés de section à ranger dans ce paragraphe (dernier d'une section).
    fn paragraphe(&self, x: &mut String, p: &Paragraphe) {
        // L'ordre des propriétés est imposé par la norme
        x.push_str("<w:p><w:pPr>");
        if (1..=3).contains(&p.titre) {
            let _ = write!(x, r#"<w:pStyle w:val="Titre{}"/>"#, p.titre);
        }
        if p.saut_de_page {
            x.push_str("<w:pageBreakBefore/>");
        }
        if p.puce {
            x.push_str(r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>"#);
        }
        if !p.taquets.is_empty() {
            x.push_str("<w:tabs>");
            for t in &p.taquets {
                let _ = write!(x, r#"<w:tab w:val="left" w:pos="{}"/>"#, twips(*t));
            }
            x.push_str("</w:tabs>");
        }
        let _ = write!(x, r#"<w:spacing w:before="{}" w:after="0""#, twips(p.avant.clamp(0.0, 400.0)));
        if p.interligne > 0.0 {
            let _ = write!(x, r#" w:line="{}" w:lineRule="atLeast""#, twips(p.interligne));
        }
        let _ = write!(x, r#"/><w:ind w:left="{}""#, twips(p.retrait.max(0.0)));
        match twips(p.premiere_ligne) {
            0 => {}
            t if t > 0 => {
                let _ = write!(x, r#" w:firstLine="{t}""#);
            }
            t => {
                let _ = write!(x, r#" w:hanging="{}""#, -t);
            }
        }
        let _ = write!(x, r#"/><w:jc w:val="{}"/></w:pPr>"#, alignement(p.alignement));
        for m in &p.morceaux {
            self.morceau(x, m);
        }
        x.push_str("</w:p>");
    }

    fn tableau(&self, x: &mut String, t: &Tableau) {
        if t.saut_de_page {
            x.push_str(PARAGRAPHE_MINUSCULE_SAUT);
        }
        let largeur: f64 = t.colonnes.iter().sum();
        let _ = write!(
            x,
            r#"<w:tbl><w:tblPr><w:tblW w:w="{}" w:type="dxa"/><w:tblInd w:w="{}" w:type="dxa"/><w:tblBorders>"#,
            twips(largeur),
            twips(t.retrait)
        );
        for cote in ["top", "left", "bottom", "right", "insideH", "insideV"] {
            let _ = write!(x, r#"<w:{cote} w:val="single" w:sz="4" w:space="0" w:color="auto"/>"#);
        }
        x.push_str(r#"</w:tblBorders><w:tblLayout w:type="fixed"/><w:tblCellMar><w:left w:w="70" w:type="dxa"/><w:right w:w="70" w:type="dxa"/></w:tblCellMar></w:tblPr><w:tblGrid>"#);
        for c in &t.colonnes {
            let _ = write!(x, r#"<w:gridCol w:w="{}"/>"#, twips(*c));
        }
        x.push_str("</w:tblGrid>");
        for ligne in &t.lignes {
            let _ = write!(x, r#"<w:tr><w:trPr><w:trHeight w:val="{}" w:hRule="atLeast"/></w:trPr>"#, twips(ligne.hauteur));
            let mut colonne = 0;
            for cellule in &ligne.cellules {
                let fin = (colonne + cellule.etendue.max(1)).min(t.colonnes.len());
                let largeur: f64 = t.colonnes.get(colonne..fin).unwrap_or_default().iter().sum();
                colonne = fin;
                let _ = write!(x, r#"<w:tc><w:tcPr><w:tcW w:w="{}" w:type="dxa"/>"#, twips(largeur));
                if cellule.etendue > 1 {
                    let _ = write!(x, r#"<w:gridSpan w:val="{}"/>"#, cellule.etendue);
                }
                match cellule.fusion.as_deref() {
                    Some("debut") => x.push_str(r#"<w:vMerge w:val="restart"/>"#),
                    Some(_) => x.push_str("<w:vMerge/>"),
                    None => {}
                }
                x.push_str("</w:tcPr>");
                for p in &cellule.paragraphes {
                    self.paragraphe(x, p);
                }
                // Une cellule contient obligatoirement un paragraphe
                if cellule.paragraphes.is_empty() {
                    x.push_str("<w:p/>");
                }
                x.push_str("</w:tc>");
            }
            x.push_str("</w:tr>");
        }
        x.push_str("</w:tbl>");
        // Sans paragraphe entre eux, Word fusionnerait deux tableaux qui se suivent
        x.push_str(PARAGRAPHE_MINUSCULE);
    }

    fn image(&mut self, x: &mut String, image: &ImageDocument) {
        let Ok(octets) = base64::engine::general_purpose::STANDARD.decode(&image.donnees) else { return };
        let extension = if octets.starts_with(&[0xFF, 0xD8]) { "jpeg" } else { "png" };
        self.images.push((extension, octets));
        let n = self.images.len();
        let (l, h) = (emu(image.largeur), emu(image.hauteur));
        let _ = write!(
            x,
            r#"<w:p><w:pPr>{}<w:spacing w:before="{}" w:after="0"/><w:ind w:left="{}"/><w:jc w:val="{}"/></w:pPr><w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{l}" cy="{h}"/><wp:docPr id="{n}" name="Image {n}"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="{n}" name="Image {n}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="image{n}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{l}" cy="{h}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#,
            if image.saut_de_page { "<w:pageBreakBefore/>" } else { "" },
            twips(image.avant.clamp(0.0, 400.0)),
            twips(image.retrait.max(0.0)),
            alignement(image.alignement),
        );
    }

    fn proprietes_section(&self, x: &mut String, s: &Section) {
        x.push_str("<w:sectPr>");
        if !self.document.en_tete.is_empty() {
            x.push_str(r#"<w:headerReference w:type="default" r:id="entete"/>"#);
        }
        if !self.document.pied.is_empty() {
            x.push_str(r#"<w:footerReference w:type="default" r:id="pied"/>"#);
        }
        let _ = write!(
            x,
            r#"<w:type w:val="nextPage"/><w:pgSz w:w="{}" w:h="{}"{}/><w:pgMar w:top="{}" w:right="{}" w:bottom="{}" w:left="{}" w:header="{}" w:footer="{}" w:gutter="0"/></w:sectPr>"#,
            twips(s.largeur),
            twips(s.hauteur),
            if s.largeur > s.hauteur { r#" w:orient="landscape""# } else { "" },
            twips(s.marges.haut),
            twips(s.marges.droite),
            twips(s.marges.bas),
            twips(s.marges.gauche),
            twips((s.marges.haut / 2.0).min(36.0)),
            twips((s.marges.bas / 2.0).min(36.0)),
        );
    }

    fn corps(&mut self) -> String {
        let mut x = format!("{ENTETE_XML}<w:document {ESPACES}><w:body>");
        let sections = &self.document.sections;
        for (i, section) in sections.iter().enumerate() {
            for bloc in &section.blocs {
                match bloc {
                    Bloc::Paragraphe(p) => self.paragraphe(&mut x, p),
                    Bloc::Tableau(t) => self.tableau(&mut x, t),
                    Bloc::Image(image) => self.image(&mut x, image),
                }
            }
            if i + 1 < sections.len() {
                // Les propriétés d'une section se rangent dans son dernier paragraphe
                x.push_str(r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/>"#);
                self.proprietes_section(&mut x, section);
                x.push_str("</w:pPr></w:p>");
            } else {
                self.proprietes_section(&mut x, section);
            }
        }
        x.push_str("</w:body></w:document>");
        x
    }

    fn bandeau(&self, balise: &str, paragraphes: &[Paragraphe]) -> String {
        let mut x = format!("{ENTETE_XML}<w:{balise} {ESPACES}>");
        for p in paragraphes {
            self.paragraphe(&mut x, p);
        }
        let _ = write!(x, "</w:{balise}>");
        x
    }

    fn styles(&self) -> String {
        let police = xml(if self.document.police.is_empty() { "Calibri" } else { &self.document.police });
        let taille = (self.document.taille_courante.clamp(4.0, 72.0) * 2.0).round();
        let mut x = format!(
            r#"{ENTETE_XML}<w:styles {ESPACES}><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="{police}" w:hAnsi="{police}" w:cs="{police}" w:eastAsia="{police}"/><w:sz w:val="{taille}"/><w:szCs w:val="{taille}"/></w:rPr></w:rPrDefault><w:pPrDefault/></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>"#
        );
        // Vrais styles de titre : ils alimentent le volet de navigation et la table des matières de Word
        for n in 1..=3 {
            let _ = write!(
                x,
                r#"<w:style w:type="paragraph" w:styleId="Titre{n}"><w:name w:val="heading {n}"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:outlineLvl w:val="{}"/></w:pPr></w:style>"#,
                n - 1
            );
        }
        x.push_str("</w:styles>");
        x
    }
}

const PARAGRAPHE_MINUSCULE: &str = r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/></w:pPr></w:p>"#;
const PARAGRAPHE_MINUSCULE_SAUT: &str = r#"<w:p><w:pPr><w:pageBreakBefore/><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/></w:pPr></w:p>"#;

/// Puce ronde, utilisée par toutes les listes.
fn numerotation() -> String {
    format!(
        r#"{ENTETE_XML}<w:numbering {ESPACES}><w:abstractNum w:abstractNumId="0"><w:multiLevelType w:val="hybridMultilevel"/><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="•"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#
    )
}

/// Produit les octets du fichier DOCX.
pub fn ecrire_docx(document: &DocumentReconstruit) -> Result<Vec<u8>, String> {
    if document.sections.is_empty() {
        return Err(tr!("Ce PDF ne contient aucune page", "This PDF has no pages"));
    }
    let mut redacteur = Redacteur { document, images: Vec::new() };
    let corps = redacteur.corps();

    const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const TYPE_WORD: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";
    let mut liens = format!(
        r#"{ENTETE_XML}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="styles" Type="{OFFICE}/styles" Target="styles.xml"/><Relationship Id="puces" Type="{OFFICE}/numbering" Target="numbering.xml"/>"#
    );
    let mut types = format!(
        r#"{ENTETE_XML}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Default Extension="jpeg" ContentType="image/jpeg"/><Override PartName="/word/document.xml" ContentType="{TYPE_WORD}.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="{TYPE_WORD}.styles+xml"/><Override PartName="/word/numbering.xml" ContentType="{TYPE_WORD}.numbering+xml"/>"#
    );
    let mut fichiers: Vec<(String, Vec<u8>)> = vec![
        ("word/document.xml".into(), corps.into_bytes()),
        ("word/styles.xml".into(), redacteur.styles().into_bytes()),
        ("word/numbering.xml".into(), numerotation().into_bytes()),
    ];
    for (id, balise, type_lien, paragraphes) in
        [("entete", "hdr", "header", &document.en_tete), ("pied", "ftr", "footer", &document.pied)]
    {
        if paragraphes.is_empty() {
            continue;
        }
        let _ = write!(liens, r#"<Relationship Id="{id}" Type="{OFFICE}/{type_lien}" Target="{type_lien}.xml"/>"#);
        let _ = write!(types, r#"<Override PartName="/word/{type_lien}.xml" ContentType="{TYPE_WORD}.{type_lien}+xml"/>"#);
        fichiers.push((format!("word/{type_lien}.xml"), redacteur.bandeau(balise, paragraphes).into_bytes()));
    }
    for (i, (extension, octets)) in redacteur.images.into_iter().enumerate() {
        let n = i + 1;
        let _ = write!(liens, r#"<Relationship Id="image{n}" Type="{OFFICE}/image" Target="media/image{n}.{extension}"/>"#);
        fichiers.push((format!("word/media/image{n}.{extension}"), octets));
    }
    liens.push_str("</Relationships>");
    types.push_str("</Types>");
    let racine = format!(
        r#"{ENTETE_XML}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="document" Type="{OFFICE}/officeDocument" Target="word/document.xml"/></Relationships>"#
    );
    // Word attend la liste des types en premier dans l'archive
    fichiers.insert(0, ("[Content_Types].xml".into(), types.into_bytes()));
    fichiers.insert(1, ("_rels/.rels".into(), racine.into_bytes()));
    fichiers.push(("word/_rels/document.xml.rels".into(), liens.into_bytes()));

    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let echec = |e: String| tr!("Échec de l'écriture du document : {e}", "Failed to write the document: {e}");
    for (nom, contenu) in fichiers {
        archive.start_file(nom, options).map_err(|e| echec(e.to_string()))?;
        archive.write_all(&contenu).map_err(|e| echec(e.to_string()))?;
    }
    archive.finish().map(Cursor::into_inner).map_err(|e| echec(e.to_string()))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Read;

    /// Document de deux pages : titre, texte mis en forme, puce, tableau à cellules fusionnées, image.
    pub fn exemple() -> DocumentReconstruit {
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(30, 20, image::Rgb([20, 90, 200])))
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let json = r#"{
          "tailleCourante": 11, "police": "Calibri",
          "enTete": [{"morceaux": [{"texte": "Société <A&B>"}]}],
          "pied": [{"alignement": "centre", "morceaux": [{"texte": "Page "}, {"numeroPage": true}]}],
          "sections": [{
            "largeur": 595, "hauteur": 842, "marges": {"haut": 72, "bas": 60, "gauche": 70, "droite": 70},
            "blocs": [
              {"type": "paragraphe", "titre": 1, "morceaux": [{"texte": "Été", "taille": 20, "gras": true}]},
              {"type": "paragraphe", "alignement": "justifie", "morceaux": [{"texte": "Un "}, {"texte": "mot", "italique": true}]},
              {"type": "paragraphe", "puce": true, "retrait": 36, "premiereLigne": -18, "morceaux": [{"texte": "Point"}]},
              {"type": "tableau", "retrait": 0, "colonnes": [100, 120], "lignes": [
                {"hauteur": 18, "cellules": [{"etendue": 2, "paragraphes": [{"morceaux": [{"texte": "Titre"}]}]}]},
                {"hauteur": 18, "cellules": [{"etendue": 1, "fusion": "debut", "paragraphes": []}, {"etendue": 1, "paragraphes": []}]},
                {"hauteur": 18, "cellules": [{"etendue": 1, "fusion": "suite", "paragraphes": []}, {"etendue": 1, "paragraphes": []}]}]},
              {"type": "image", "donnees": "IMAGE", "largeur": 90, "hauteur": 60, "alignement": "centre", "retrait": 0, "avant": 6},
              {"type": "paragraphe", "sautDePage": true, "morceaux": [{"texte": "Page 2"}]}
            ]}]}"#;
        let donnees = base64::engine::general_purpose::STANDARD.encode(png);
        serde_json::from_str(&json.replace("IMAGE", &donnees)).unwrap()
    }

    fn lire_partie(docx: &[u8], nom: &str) -> String {
        let mut archive = zip::ZipArchive::new(Cursor::new(docx)).unwrap();
        let mut texte = String::new();
        archive.by_name(nom).unwrap().read_to_string(&mut texte).unwrap();
        texte
    }

    #[test]
    fn ecrit_un_document_complet() {
        let docx = ecrire_docx(&exemple()).unwrap();
        let corps = lire_partie(&docx, "word/document.xml");
        assert!(corps.contains(r#"<w:pStyle w:val="Titre1"/>"#));
        assert!(corps.contains(r#"<w:t xml:space="preserve">Été</w:t>"#));
        assert!(corps.contains(r#"<w:gridSpan w:val="2"/>"#));
        assert!(corps.contains(r#"<w:vMerge w:val="restart"/>"#));
        assert!(corps.contains(r#"r:embed="image1""#));
        assert!(corps.contains("<w:pageBreakBefore/>"));
        assert!(lire_partie(&docx, "word/header.xml").contains("Société &lt;A&amp;B&gt;"));
        assert!(lire_partie(&docx, "word/footer.xml").contains(" PAGE "));
        // Chaque partie est du XML bien formé
        for partie in ["word/document.xml", "word/styles.xml", "word/numbering.xml", "word/header.xml", "[Content_Types].xml", "word/_rels/document.xml.rels"] {
            resvg::usvg::roxmltree::Document::parse(&lire_partie(&docx, partie)).unwrap_or_else(|e| panic!("{partie} : {e}"));
        }
    }

    #[test]
    fn retire_les_caracteres_interdits() {
        assert_eq!(xml("a\u{0}b<c\u{b}"), "ab&lt;c");
        assert_eq!(twips(f64::NAN), 0);
    }
}
