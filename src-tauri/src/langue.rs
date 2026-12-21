//! Langue des messages produits par le cœur Rust (erreurs, noms de fichiers).
//!
//! L'interface choisit la langue et la transmet avec `definir_langue`. Chaque message est écrit
//! dans les deux langues, côte à côte, avec la macro `tr!` :
//! `tr!("Image illisible : {e}", "Unreadable image: {e}")`.

use std::sync::atomic::{AtomicBool, Ordering};

static ANGLAIS: AtomicBool = AtomicBool::new(false);

/// Vrai si l'interface est affichée en anglais.
pub fn anglais() -> bool {
    ANGLAIS.load(Ordering::Relaxed)
}

/// Commande appelée depuis l'interface : `invoke("definir_langue", { langue: "en" })`.
#[tauri::command]
pub fn definir_langue(langue: String) {
    ANGLAIS.store(langue == "en", Ordering::Relaxed);
}

/// Message dans la langue courante, avec la même syntaxe que `format!`.
#[macro_export]
macro_rules! tr {
    ($francais:literal, $anglais:literal $(, $argument:expr)* $(,)?) => {
        if $crate::langue::anglais() {
            format!($anglais $(, $argument)*)
        } else {
            format!($francais $(, $argument)*)
        }
    };
}

/// « 512 Ko », « 1,5 Mo » (ou « 512 KB », « 1.5 MB ») : pour les messages d'erreur.
pub fn taille_lisible(octets: u64) -> String {
    let mo = octets >= 1024 * 1024;
    let valeur = octets as f64 / if mo { 1024.0 * 1024.0 } else { 1024.0 };
    let nombre = format!("{valeur:.1}");
    let nombre = nombre.strip_suffix(".0").unwrap_or(&nombre);
    match (anglais(), mo) {
        (true, true) => format!("{nombre} MB"),
        (true, false) => format!("{nombre} KB"),
        (false, true) => format!("{} Mo", nombre.replace('.', ",")),
        (false, false) => format!("{} Ko", nombre.replace('.', ",")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn affiche_une_taille() {
        assert_eq!(taille_lisible(512 * 1024), "512 Ko");
        assert_eq!(taille_lisible(1024 * 1024 * 3 / 2), "1,5 Mo");
    }
}
