//! Conversions Word → PDF et PDF → Word, entièrement réalisées par Allotrope : ni Microsoft Word ni
//! LibreOffice ne sont nécessaires, et tout fonctionne de la même façon sur chaque système.
//!
//! - **Word → PDF** : la crate `office2pdf` (Apache-2.0) lit le document et le met en page avec Typst.
//! - **PDF → Word** : un PDF ne contient que du texte placé à des coordonnées. L'interface le lit avec
//!   pdf.js et reconstitue paragraphes, titres, listes, tableaux et images
//!   (`src/lib/pdf/reconstruction.ts`) ; ce module écrit le résultat au format DOCX.

use crate::conversion::{enregistrer, extension_de, nom_sans_extension};
use crate::docx::{ecrire_docx, DocumentReconstruit};
use crate::tr;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Documents que l'on sait transformer en PDF : le format moderne de Word et ses variantes.
pub const EXTENSIONS_DOCUMENT: &[&str] = &["docx", "docm", "dotx"];

/// Pile du fil de conversion : la mise en page est très récursive (tableaux imbriqués…).
const PILE: usize = 64 * 1024 * 1024;

/// Résultat renvoyé à l'interface.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultatBureautique {
    pub chemin: PathBuf,
    pub taille: u64,
}

/// Transforme le document Word `source` en `dossier/nom.pdf`.
#[tauri::command]
pub async fn document_vers_pdf(source: PathBuf, dossier: PathBuf) -> Result<ResultatBureautique, String> {
    tauri::async_runtime::spawn_blocking(move || convertir_en_pdf(&source, &dossier))
        .await
        .map_err(|e| tr!("Conversion interrompue : {e}", "Conversion interrupted: {e}"))?
}

pub fn convertir_en_pdf(source: &Path, dossier: &Path) -> Result<ResultatBureautique, String> {
    if !EXTENSIONS_DOCUMENT.contains(&extension_de(source).as_str()) {
        return Err(tr!(
            "Ce type de document n'est pas pris en charge : enregistrez-le d'abord au format DOCX",
            "This type of document is not supported: save it as DOCX first"
        ));
    }
    let octets =
        std::fs::read(source).map_err(|e| tr!("Impossible d'ouvrir le fichier : {e}", "Cannot open the file: {e}"))?;
    // Un fil à part : pile confortable, et un document qui ferait échouer le moteur ne ferme pas Allotrope
    let pdf = std::thread::Builder::new()
        .stack_size(PILE)
        .spawn(move || {
            use office2pdf::config::{ConvertOptions, Format};
            office2pdf::convert_bytes(&octets, Format::Docx, &ConvertOptions::default())
                .map(|r| r.pdf)
                .map_err(|e| e.to_string())
        })
        .map_err(|e| e.to_string())
        .and_then(|fil| fil.join().unwrap_or_else(|_| Err("office2pdf".into())))
        .map_err(|e| tr!("Impossible de convertir ce document : {e}", "Cannot convert this document: {e}"))?;
    let chemin = enregistrer(dossier, &nom_sans_extension(source), "pdf", &pdf)?;
    Ok(ResultatBureautique { chemin, taille: pdf.len() as u64 })
}

/// Enregistre dans `dossier/nom.docx` le document reconstitué par l'interface à partir du PDF `source`.
#[tauri::command]
pub async fn enregistrer_docx(
    source: PathBuf,
    dossier: PathBuf,
    document: DocumentReconstruit,
) -> Result<ResultatBureautique, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let octets = ecrire_docx(&document)?;
        let chemin = enregistrer(&dossier, &nom_sans_extension(&source), "docx", &octets)?;
        Ok(ResultatBureautique { chemin, taille: octets.len() as u64 })
    })
    .await
    .map_err(|e| tr!("Conversion interrompue : {e}", "Conversion interrupted: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversion::tests::dossier_test;

    #[test]
    fn refuse_un_document_inconnu() {
        assert!(convertir_en_pdf(Path::new("photo.png"), &std::env::temp_dir()).is_err());
        // Ancien format de Word : le message indique quoi faire
        assert!(convertir_en_pdf(Path::new("lettre.doc"), &std::env::temp_dir()).unwrap_err().contains("DOCX"));
    }

    #[test]
    fn signale_un_document_abime() {
        let dossier = dossier_test("word-abime");
        let source = dossier.join("abime.docx");
        std::fs::write(&source, b"ceci n'est pas un document").unwrap();
        assert!(convertir_en_pdf(&source, &dossier).is_err());
        assert_eq!(std::fs::read_dir(&dossier).unwrap().count(), 1, "aucun PDF ne doit être créé");
        std::fs::remove_dir_all(&dossier).unwrap();
    }

    /// Aller complet : un document écrit par Allotrope devient un PDF qui contient son texte.
    #[test]
    fn transforme_un_docx_en_pdf() {
        let dossier = dossier_test("word-pdf");
        let source = dossier.join("Rapport été.docx");
        std::fs::write(&source, ecrire_docx(&crate::docx::tests::exemple()).unwrap()).unwrap();
        let resultat = convertir_en_pdf(&source, &dossier).unwrap();
        assert_eq!(resultat.chemin.file_name().unwrap(), "Rapport été.pdf");
        let pdf = lopdf::Document::load(&resultat.chemin).unwrap();
        assert_eq!(pdf.get_pages().len(), 2);
        std::fs::remove_dir_all(&dossier).unwrap();
    }
}
