// Lien avec les modules Rust `fichiers`, `conversion`, `compression` et `media` (src-tauri/src/) et outils d'affichage.
import { Channel, invoke } from "@tauri-apps/api/core";
import { PORTABLE } from "./edition";
import { langue, t } from "./i18n.svelte";

/** Familles de fichiers de la barre latérale (les PDF ont leur propre page : Outils PDF). */
export type Famille = "image" | "video" | "audio";
export type FormatImage = "jpeg" | "png" | "webp" | "svg" | "bmp" | "tiff" | "gif" | "ico" | "tga" | "qoi";
export type FormatMedia = "mp4" | "webm" | "mkv" | "mov" | "gif" | "mp3" | "m4a" | "ogg" | "opus" | "flac" | "wav";
/** Format de sortie : image, ou audio / vidéo (selon la famille du fichier source). */
export type FormatSortie = FormatImage | FormatMedia;
export type Mode = "convertir" | "compresser";

/** Miroir de la structure Rust `InfoFichier`. */
export interface InfoFichier {
  chemin: string;
  nom: string;
  extension: string;
  taille: number;
  famille: Famille | null;
  /** [largeur, hauteur] en pixels (images lisibles et vidéos). */
  dimensions: [number, number] | null;
  /** Durée en secondes (audio et vidéo). */
  duree: number | null;
  /** Formats de conversion proposés, le format par défaut en premier. */
  formatsSortie: FormatSortie[];
  compressible: boolean;
}

/** Résultat d'une conversion ou d'une compression. `chemin` est `null` si aucun fichier n'a été créé. */
export interface Resultat {
  chemin: string | null;
  taille: number;
  /** Compression : faux si le poids demandé n'a pas pu être atteint (le résultat est le plus léger possible). */
  objectifAtteint?: boolean;
}

export type Etat = "attente" | "encours" | "termine" | "erreur";

/** Un fichier de la file d'attente et l'avancement de son traitement. */
export interface ElementFile {
  info: InfoFichier;
  /** Format de conversion choisi ; `null` si aucun format n'est (encore) choisi. */
  format: FormatSortie | null;
  etat: Etat;
  /** Avancement en pourcentage (audio et vidéo). */
  progression?: number;
  resultat?: Resultat;
  erreur?: string;
}

/** Vrai pour les fichiers traités par FFmpeg (audio et vidéo). */
export function estMedia(info: InfoFichier): boolean {
  return info.famille === "video" || info.famille === "audio";
}

/** Vrai si l'élément peut être traité dans le mode donné. */
export function traitable(element: ElementFile, mode: Mode): boolean {
  return mode === "convertir" ? element.format !== null : element.info.compressible;
}

// --- Compression ---

/** Réglage de la compression : par taux, ou par taille de fichier cible. */
export type TypeCompression = "taux" | "taille";
/** Niveaux prêts à l'emploi de la compression par taille cible. */
export type Niveau = "faible" | "moyenne" | "forte";

export interface OptionsCompression {
  type: TypeCompression;
  /** Réduction de poids demandée, en pourcentage : 40 donne un fichier 40 % plus léger. */
  taux: number;
  /** Compression par taille : niveau choisi, ou `null` si c'est le curseur (`tailleCible`) qui compte. */
  niveau: Niveau | null;
  /** Taille maximale par fichier, en octets. */
  tailleCible: number;
  /** Plus grand côté de l'image, en pixels ; `null` = taille d'origine. */
  tailleMax: number | null;
  /** Hauteur maximale des vidéos (720 pour du 720p) ; `null` = définition d'origine. */
  hauteurMax: number | null;
}

export const OPTIONS_COMPRESSION_DEFAUT: OptionsCompression = {
  type: "taux",
  taux: 40,
  niveau: "moyenne",
  tailleCible: 500 * 1024,
  tailleMax: null,
  hauteurMax: null,
};

/** Niveaux proposés : la taille visée est une part de celle du fichier d'origine. */
export const NIVEAUX: { id: Niveau; readonly libelle: string; taux: number }[] = [
  { id: "faible", get libelle() { return t("Compression faible"); }, taux: 25 },
  { id: "moyenne", get libelle() { return t("Compression moyenne"); }, taux: 50 },
  { id: "forte", get libelle() { return t("Forte compression"); }, taux: 75 },
];

/** Crans du curseur de taille cible, en octets : de 50 Ko à 1 Go. */
export const PALIERS_TAILLE: number[] = [
  ...[50, 75, 100, 150, 200, 300, 400, 500, 750].map((n) => n * 1024),
  ...[1, 1.5, 2, 3, 4, 5, 8, 10, 15, 20, 25, 50, 75, 100, 150, 200, 300, 500, 750, 1024].map((n) => n * 1024 * 1024),
];

/** Cran le plus proche d'une taille (en proportion : 90 Ko est plus près de 100 que de 75). */
export function palierProche(octets: number): number {
  const ecarts = PALIERS_TAILLE.map((p) => Math.abs(Math.log(p / octets)));
  return ecarts.indexOf(Math.min(...ecarts));
}

/** Vrai si l'on vise une même taille maximale pour tous les fichiers (curseur de taille). */
export function viseUneTaille(options: OptionsCompression): boolean {
  return options.type === "taille" && options.niveau === null;
}

/** Objectif transmis au cœur Rust : une taille en octets, ou sinon un taux de réduction. */
export function objectif(options: OptionsCompression): { taux: number; tailleCible: number | null } {
  if (viseUneTaille(options)) return { taux: options.taux, tailleCible: options.tailleCible };
  const niveau = options.type === "taille" ? NIVEAUX.find((n) => n.id === options.niveau) : undefined;
  return { taux: niveau?.taux ?? options.taux, tailleCible: null };
}

/** Réglages de compression enregistrés, complétés et convertis s'ils viennent d'une ancienne version. */
export function lireCompression(lus: unknown): OptionsCompression {
  if (!lus || typeof lus !== "object") return { ...OPTIONS_COMPRESSION_DEFAUT };
  // Avant : `tailleCible` était exprimée dans une `unite` (Ko ou Mo), et les niveaux n'existaient pas
  const { unite, ...reste } = lus as Partial<OptionsCompression> & { unite?: "Ko" | "Mo" };
  const options = { ...OPTIONS_COMPRESSION_DEFAUT, ...reste };
  if (unite) {
    options.tailleCible = Math.round((reste.tailleCible ?? 500) * (unite === "Mo" ? 1024 * 1024 : 1024));
    if (options.type === "taille") options.niveau = null;
  }
  if (!(options.tailleCible > 0)) options.tailleCible = OPTIONS_COMPRESSION_DEFAUT.tailleCible;
  return options;
}

/** Choix proposés pour la taille maximale (plus grand côté, en pixels) ; `null` = taille d'origine. */
export const TAILLES_MAX: { valeur: number | null; readonly libelle: string }[] = [
  { valeur: null, get libelle() { return t("Taille d'origine"); } },
  { valeur: 3840, libelle: "3840 px (4K)" },
  { valeur: 2560, libelle: "2560 px" },
  { valeur: 1920, libelle: "1920 px (Full HD)" },
  { valeur: 1280, libelle: "1280 px" },
  { valeur: 800, libelle: "800 px" },
];

/** Choix proposés pour la définition maximale des vidéos ; `null` = définition d'origine. */
export const HAUTEURS_MAX: { valeur: number | null; readonly libelle: string }[] = [
  { valeur: null, get libelle() { return t("Définition d'origine"); } },
  { valeur: 2160, libelle: "2160p (4K)" },
  { valeur: 1440, libelle: "1440p" },
  { valeur: 1080, libelle: "1080p (Full HD)" },
  { valeur: 720, libelle: "720p (HD)" },
  { valeur: 480, libelle: "480p" },
];

// --- Appels au cœur Rust ---

/** Demande au cœur Rust d'analyser des chemins (les dossiers sont ignorés). */
export function analyserFichiers(chemins: string[]): Promise<InfoFichier[]> {
  return invoke<InfoFichier[]>("analyser_fichiers", { chemins });
}

/** Convertit une image ; rejette la promesse avec un message (dans la langue de l'interface) en cas d'échec. */
export function convertirImage(
  source: string,
  dossier: string,
  format: FormatImage,
  qualite: number,
): Promise<Resultat> {
  return invoke<Resultat>("convertir_image", { source, dossier, format, qualite });
}

/** Compresse une image en gardant son format. */
export function compresserImage(
  source: string,
  dossier: string,
  options: OptionsCompression,
): Promise<Resultat> {
  return invoke<Resultat>("compresser_image", {
    source,
    dossier,
    ...objectif(options),
    tailleMax: options.tailleMax,
  });
}

/** Opération audio / vidéo (miroir de l'énumération Rust `OperationMedia`). */
export type OperationMedia =
  | { type: "convertir"; format: FormatMedia }
  | { type: "compresser"; taux: number; tailleCible: number | null; hauteurMax: number | null };

/**
 * Convertit ou compresse un fichier audio / vidéo avec FFmpeg.
 * `onprogression` reçoit l'avancement (0 à 100) en temps réel, par un canal Tauri.
 */
export function traiterMedia(
  source: string,
  dossier: string,
  operation: OperationMedia,
  onprogression: (pourcentage: number) => void,
): Promise<Resultat> {
  const progression = new Channel<{ pourcentage: number }>();
  progression.onmessage = (message) => onprogression(message.pourcentage);
  return invoke<Resultat>("traiter_media", { source, dossier, operation, progression });
}

/** Arrête le traitement audio / vidéo en cours de `source`. */
export function annulerMedia(source: string): Promise<void> {
  return invoke("annuler_media", { source });
}

/** Opération FFmpeg correspondant au mode et aux réglages choisis. */
export function operationMedia(element: ElementFile, mode: Mode, options: OptionsCompression): OperationMedia {
  if (mode === "convertir") return { type: "convertir", format: element.format as FormatMedia };
  return {
    type: "compresser",
    ...objectif(options),
    hauteurMax: options.hauteurMax,
  };
}

// --- Présentation ---

export const LIBELLES_FORMAT: Record<FormatSortie, string> = {
  mp4: "MP4",
  webm: "WEBM",
  mkv: "MKV",
  mov: "MOV",
  mp3: "MP3",
  m4a: "M4A",
  ogg: "OGG",
  opus: "OPUS",
  flac: "FLAC",
  wav: "WAV",
  jpeg: "JPG",
  png: "PNG",
  webp: "WEBP",
  svg: "SVG",
  tiff: "TIFF",
  bmp: "BMP",
  gif: "GIF",
  ico: "ICO",
  tga: "TGA",
  qoi: "QOI",
};

/**
 * Présentation de chaque famille (voir DESIGN.md, « Couleur par famille de fichiers »).
 * - `libelle` et `nom` sont calculés à chaque lecture, pour suivre la langue de l'interface ;
 * - `extensions` sert uniquement au filtre du sélecteur de fichiers ; la détection fait foi côté Rust ;
 * - `cibles` : formats proposés dans l'onglet Conversion de la page de la famille ;
 * - `conversion` / `compression` : message si l'outil n'est pas encore disponible pour cette famille.
 */
export const FAMILLES: Record<
  Famille,
  {
    readonly libelle: string;
    readonly nom: string;
    couleur: string;
    texte: string;
    formats: string;
    extensions: string[];
    cibles: { id: string; readonly libelle: string }[];
    conversion: string | null;
    compression: string | null;
  }
> = {
  image: {
    get libelle() { return t("Images"); },
    get nom() { return t("images"); },
    couleur: "var(--famille-image)",
    texte: "var(--abysse)",
    formats: "JPG · PNG · WEBP · SVG · TIFF · JXL…",
    // Miroir de EXTENSIONS_LISIBLES (conversion.rs), plus HEIC / AVIF reconnus mais pas encore lisibles
    extensions: [
      "jpg", "jpeg", "jfif", "jpe", "png", "apng", "webp", "bmp", "dib", "tif", "tiff", "ico", "tga",
      "qoi", "pbm", "pgm", "ppm", "pnm", "pam", "hdr", "exr", "dds", "ff", "svg", "svgz", "jxl",
      "heic", "heif", "avif",
    ],
    cibles: (["jpeg", "png", "webp", "svg", "tiff", "bmp", "gif", "ico", "tga", "qoi"] as FormatImage[]).map((id) => ({
      id,
      libelle: LIBELLES_FORMAT[id],
    })),
    conversion: null,
    compression: null,
  },
  video: {
    get libelle() { return t("Vidéo"); },
    get nom() { return t("vidéos"); },
    couleur: "var(--famille-video)",
    texte: "var(--blanc)",
    formats: "MP4 · MOV · MKV · AVI · GIF…",
    // Miroir de EXTENSIONS_VIDEO (media.rs)
    extensions: ["mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "flv", "mpg", "mpeg", "ts", "mts", "m2ts", "3gp", "ogv", "gif"],
    cibles: [
      { id: "mp4", libelle: "MP4" },
      { id: "webm", libelle: "WEBM" },
      { id: "mkv", libelle: "MKV" },
      { id: "mov", libelle: "MOV" },
      { id: "gif", libelle: "GIF" },
      { id: "mp3", get libelle() { return t("MP3 (son)"); } },
      { id: "m4a", get libelle() { return t("M4A (son)"); } },
      { id: "wav", get libelle() { return t("WAV (son)"); } },
    ],
    conversion: null,
    compression: null,
  },
  audio: {
    get libelle() { return t("Audio"); },
    get nom() { return t("fichiers audio"); },
    couleur: "var(--famille-audio)",
    texte: "var(--abysse)",
    formats: "MP3 · WAV · FLAC · M4A · OGG…",
    // Miroir de EXTENSIONS_AUDIO (media.rs)
    extensions: ["mp3", "wav", "flac", "ogg", "oga", "m4a", "aac", "opus", "wma", "aiff", "aif", "ac3", "amr", "mka"],
    cibles: [
      { id: "mp3", libelle: "MP3" },
      { id: "m4a", libelle: "M4A" },
      { id: "ogg", libelle: "OGG" },
      { id: "opus", libelle: "OPUS" },
      { id: "flac", libelle: "FLAC" },
      { id: "wav", libelle: "WAV" },
    ],
    conversion: null,
    compression: null,
  },
};

/** Familles proposées dans l'interface (la version portable, sans FFmpeg, ne traite que les images). */
export const LISTE_FAMILLES = (Object.entries(FAMILLES) as [Famille, (typeof FAMILLES)[Famille]][]).filter(
  ([id]) => !PORTABLE || id === "image",
);

const NOMBRES = {
  fr: new Intl.NumberFormat("fr-FR", { maximumFractionDigits: 1 }),
  en: new Intl.NumberFormat("en-US", { maximumFractionDigits: 1 }),
};
const UNITES = {
  fr: ["octets", "Ko", "Mo", "Go", "To"],
  en: ["bytes", "KB", "MB", "GB", "TB"],
};

/** Taille lisible : « 640 Ko », « 2,4 Mo » en français, « 640 KB », « 2.4 MB » en anglais. */
export function formaterTaille(octets: number): string {
  const unites = UNITES[langue()];
  let valeur = octets;
  let i = 0;
  while (valeur >= 1024 && i < unites.length - 1) {
    valeur /= 1024;
    i++;
  }
  return `${NOMBRES[langue()].format(valeur)} ${unites[i]}`;
}
