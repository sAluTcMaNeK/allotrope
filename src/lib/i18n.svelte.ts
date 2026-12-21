// Langue de l'interface : français ou anglais.
//
// Les textes sont écrits en français dans les composants, entourés de `t("…")`. En anglais, `t` renvoie
// la traduction trouvée dans `anglais.ts`. Un texte absent de ce dictionnaire est signalé par
// `npm run check` : on ne peut donc pas oublier une traduction.
import { invoke } from "@tauri-apps/api/core";
import { ANGLAIS } from "./anglais";

export type Langue = "fr" | "en";
/** Choix des Paramètres : « auto » suit la langue du système. */
export type ChoixLangue = "auto" | Langue;
export type Texte = keyof typeof ANGLAIS;

function langueSysteme(): Langue {
  return navigator.language.toLowerCase().startsWith("fr") ? "fr" : "en";
}

let courante = $state<Langue>(langueSysteme());

/** Langue affichée. Lue dans un composant, elle le met à jour quand elle change. */
export function langue(): Langue {
  return courante;
}

/** Change la langue de l'interface et celle des messages du cœur Rust. */
export function appliquerLangue(choix: ChoixLangue) {
  courante = choix === "auto" ? langueSysteme() : choix;
  document.documentElement.lang = courante;
  invoke("definir_langue", { langue: courante }).catch(() => {});
}

function remplir(texte: string, valeurs?: Record<string, string | number>): string {
  if (!valeurs) return texte;
  return texte.replace(/\{(\w+)\}/g, (entier, nom) => String(valeurs[nom] ?? entier));
}

/** Traduit un texte ; `{nom}` est remplacé par la valeur correspondante. */
export function t(texte: Texte, valeurs?: Record<string, string | number>): string {
  return remplir(courante === "en" ? ANGLAIS[texte] : texte, valeurs);
}

/** Choisit le singulier ou le pluriel selon `n` (« 0 fichier », mais « 0 files »). `{n}` est rempli. */
export function tn(n: number, singulier: Texte, pluriel: Texte, valeurs?: Record<string, string | number>): string {
  const auSingulier = courante === "en" ? n === 1 : n < 2;
  return t(auSingulier ? singulier : pluriel, { n, ...valeurs });
}

/** « 40 % » en français, « 40% » en anglais. */
export function pourcent(n: number): string {
  return courante === "en" ? `${n}%` : `${n} %`;
}
