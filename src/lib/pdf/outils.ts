// Liste des outils PDF, partagée par la page « Outils PDF » et le menu « Outil PDF » des cartes
// de fichiers de l'accueil.
import type { Component } from "svelte";
import { ArrowDownUp, FileText, FileType, ImageDown, ImagePlus, Images, Layers, Shrink, Trash } from "@lucide/svelte";
import { t } from "../i18n.svelte";

export type IdOutil =
  | "fusionner"
  | "reorganiser"
  | "supprimer"
  | "images"
  | "compresser"
  | "extraire-images"
  | "en-images"
  | "pdf-texte"
  | "word";

export interface Outil {
  id: IdOutil;
  /** Textes calculés à chaque lecture, pour suivre la langue de l'interface. */
  readonly titre: string;
  readonly description: string;
  icone: Component<{ size?: number; strokeWidth?: number }>;
  /** Fichiers que l'outil reçoit : des PDF, des images ou des documents Word. */
  entree: "pdf" | "image" | "document";
  /** Outil pas encore disponible : la cartouche est affichée mais inactive. */
  bientot?: string;
}

export const OUTILS_PDF: Outil[] = [
  {
    id: "fusionner",
    get titre() {
      return t("Fusionner des PDF");
    },
    get description() {
      return t("Assemblez plusieurs PDF en un seul document.");
    },
    icone: Layers,
    entree: "pdf",
  },
  {
    id: "reorganiser",
    get titre() {
      return t("Réorganiser les pages");
    },
    get description() {
      return t("Changez l'ordre des pages et faites-les pivoter.");
    },
    icone: ArrowDownUp,
    entree: "pdf",
  },
  {
    id: "supprimer",
    get titre() {
      return t("Supprimer des pages");
    },
    get description() {
      return t("Retirez les pages inutiles d'un PDF.");
    },
    icone: Trash,
    entree: "pdf",
  },
  {
    id: "images",
    get titre() {
      return t("Images en PDF");
    },
    get description() {
      return t("Une photo ou un scan par page, dans l'ordre choisi.");
    },
    icone: ImagePlus,
    entree: "image",
  },
  {
    id: "compresser",
    get titre() {
      return t("Compresser un PDF");
    },
    get description() {
      return t("Allégez un PDF pour l'envoyer par e-mail.");
    },
    icone: Shrink,
    entree: "pdf",
  },
  {
    id: "extraire-images",
    get titre() {
      return t("Extraire les images");
    },
    get description() {
      return t("Récupérez les photos d'un PDF, une à une ou toutes en ZIP.");
    },
    icone: ImageDown,
    entree: "pdf",
  },
  {
    id: "en-images",
    get titre() {
      return t("PDF en images");
    },
    get description() {
      return t("Exportez chaque page en PNG, JPG ou WEBP.");
    },
    icone: Images,
    entree: "pdf",
  },
  {
    id: "pdf-texte",
    get titre() {
      return t("PDF en Word");
    },
    get description() {
      return t("Transformez un PDF en document Word modifiable.");
    },
    icone: FileType,
    entree: "pdf",
  },
  {
    id: "word",
    get titre() {
      return t("Word en PDF");
    },
    get description() {
      return t("Transformez un document Word (DOCX) en PDF.");
    },
    icone: FileText,
    entree: "document",
  },
];

/** Demande d'ouverture d'un outil PDF avec des fichiers déjà chargés (depuis l'accueil). */
export interface DemandeOutilPdf {
  outil: IdOutil;
  fichiers: string[];
}
