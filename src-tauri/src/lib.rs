mod bureautique;
mod compression;
mod conversion;
mod docx;
mod export_pages;
mod fichiers;
mod langue;
mod media;
mod ouverture;
mod pdf;
mod pdf_images;

use tauri::Manager;

/// Vrai pour la version portable (option de compilation `portable`, voir Cargo.toml).
pub const PORTABLE: bool = cfg!(feature = "portable");

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Une seule fenêtre Allotrope : un nouveau lancement (clic droit « Convertir avec Allotrope »
        // sur plusieurs fichiers) transmet ses fichiers à la fenêtre déjà ouverte.
        // Ce plugin doit être enregistré en premier.
        .plugin(tauri_plugin_single_instance::init(|app, arguments, dossier_courant| {
            ouverture::nouvelle_instance(app, arguments, dossier_courant);
        }))
        // Indique à l'interface, avant tout autre script, s'il s'agit de la version portable :
        // c'est l'option de compilation Rust qui décide, l'interface ne fait que la lire.
        .plugin(
            tauri::plugin::Builder::<tauri::Wry, ()>::new("edition")
                .js_init_script(format!("window.__ALLOTROPE_PORTABLE__ = {PORTABLE};"))
                .build(),
        )
        // Sélecteur de fichiers et de dossiers natif
        .plugin(tauri_plugin_dialog::init())
        // Afficher un fichier converti dans l'explorateur
        .plugin(tauri_plugin_opener::init())
        // Lancer FFmpeg (sidecar) pour l'audio et la vidéo
        .plugin(tauri_plugin_shell::init())
        // Mises à jour : vérifie et installe les nouvelles versions publiées sur GitHub (signées)
        .plugin(tauri_plugin_updater::Builder::new().build())
        // Redémarrage de l'application après l'installation d'une mise à jour
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            // Fichiers passés au premier lancement : l'interface les demandera une fois prête
            let arguments: Vec<String> = std::env::args().collect();
            let dossier_courant = std::env::current_dir().unwrap_or_default();
            let chemins = ouverture::chemins_depuis_arguments(&arguments, &dossier_courant);
            app.manage(ouverture::FichiersAuDemarrage(std::sync::Mutex::new(chemins)));
            Ok(())
        })
        // Commandes Rust accessibles depuis l'interface avec `invoke`
        .invoke_handler(tauri::generate_handler![
            fichiers::analyser_fichiers,
            conversion::convertir_image,
            conversion::apercu_image,
            compression::compresser_image,
            media::infos_media,
            media::traiter_media,
            media::annuler_media,
            pdf::infos_pdf,
            pdf::lire_pdf,
            pdf::assembler_pdf,
            pdf::images_en_pdf,
            pdf_images::compresser_pdf,
            pdf_images::analyser_images_pdf,
            pdf_images::extraire_images_pdf,
            export_pages::export_pages_debut,
            export_pages::export_pages_ajouter,
            export_pages::export_pages_fin,
            export_pages::export_pages_annuler,
            bureautique::enregistrer_docx,
            bureautique::document_vers_pdf,
            ouverture::fichiers_au_demarrage,
            langue::definir_langue
        ])
        .run(tauri::generate_context!())
        .expect("erreur au lancement de l'application Tauri");
}
