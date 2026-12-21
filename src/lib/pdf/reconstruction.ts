// Reconstitution d'un document modifiable à partir d'un PDF (outil « PDF en Word »).
//
// Un PDF ne connaît ni paragraphe ni tableau : seulement des bouts de texte, des traits et des images
// posés à des coordonnées. On retrouve la structure par étapes, page par page :
//   1. `lirePage` relève textes, traits et images avec pdf.js ;
//   2. les traits qui se croisent forment les tableaux (`trouverTableaux`) ;
//   3. le reste du texte est découpé en colonnes, en lignes, puis en paragraphes ;
//   4. ce qui se répète en haut et en bas des pages devient l'en-tête et le pied de page.
// Le résultat est envoyé au cœur Rust, qui écrit le fichier DOCX (src-tauri/src/docx.rs).
//
// Coordonnées : en points, origine en haut à gauche de la page, `y` vers le bas.
import type { PDFDocumentProxy, PDFPageProxy } from "pdfjs-dist";

// --- Document produit (miroir des structures Rust de docx.rs) ---

export interface Morceau {
  texte: string;
  police: string;
  taille: number;
  gras: boolean;
  italique: boolean;
  souligne: boolean;
  numeroPage?: boolean;
}

export interface Paragraphe {
  alignement: "gauche" | "centre" | "droite" | "justifie";
  retrait: number;
  premiereLigne: number;
  avant: number;
  interligne: number;
  titre: number;
  puce: boolean;
  sautDePage?: boolean;
  taquets: number[];
  morceaux: Morceau[];
}

interface Cellule {
  etendue: number;
  fusion?: "debut" | "suite";
  paragraphes: Paragraphe[];
}

export type Bloc =
  | ({
      type: "paragraphe";
      /** La dernière ligne va jusqu'au bord : le texte peut se poursuivre sur la page suivante. */
      pleine?: boolean;
    } & Paragraphe)
  | {
      type: "tableau";
      retrait: number;
      colonnes: number[];
      lignes: { hauteur: number; cellules: Cellule[] }[];
      sautDePage?: boolean;
    }
  | {
      type: "image";
      donnees: string;
      largeur: number;
      hauteur: number;
      alignement: Paragraphe["alignement"];
      retrait: number;
      avant: number;
      sautDePage?: boolean;
    };

export interface Section {
  largeur: number;
  hauteur: number;
  marges: { haut: number; bas: number; gauche: number; droite: number };
  blocs: Bloc[];
}

export interface DocumentReconstruit {
  tailleCourante: number;
  police: string;
  sections: Section[];
  enTete: Paragraphe[];
  pied: Paragraphe[];
}

// --- Éléments relevés sur une page ---

type Matrice = [number, number, number, number, number, number];

interface Texte {
  texte: string;
  x: number;
  /** Ligne de base. */
  y: number;
  largeur: number;
  taille: number;
  police: string;
  gras: boolean;
  italique: boolean;
  souligne: boolean;
}

/** Trait horizontal (`y1 === y2`) ou vertical (`x1 === x2`). */
interface Trait {
  x1: number;
  y1: number;
  x2: number;
  y2: number;
}

interface ImagePlacee {
  x: number;
  y: number;
  largeur: number;
  hauteur: number;
  donnees: string;
}

interface PageLue {
  numero: number;
  largeur: number;
  hauteur: number;
  textes: Texte[];
  traits: Trait[];
  images: ImagePlacee[];
}

interface Ligne {
  textes: Texte[];
  x: number;
  droite: number;
  y: number;
  taille: number;
}

/** Image décodée par pdf.js : pixels bruts (`kind` : 1 = noir et blanc, 2 = RVB, 3 = RVBA) ou bitmap. */
export interface ImagePdf {
  width: number;
  height: number;
  kind?: number;
  data?: Uint8Array | Uint8ClampedArray;
  bitmap?: ImageBitmap;
}

export interface Outils {
  /** Codes des opérations de dessin (`OPS` de pdf.js). */
  ops: Record<string, number>;
  /** Encode une image en PNG ou JPEG, en base64. `null` si c'est impossible. */
  encoderImage: (image: ImagePdf) => Promise<string | null>;
}

// --- 1. Lecture d'une page ---

const multiplier = (m: Matrice, n: Matrice): Matrice => [
  m[0] * n[0] + m[2] * n[1],
  m[1] * n[0] + m[3] * n[1],
  m[0] * n[2] + m[2] * n[3],
  m[1] * n[2] + m[3] * n[3],
  m[0] * n[4] + m[2] * n[5] + m[4],
  m[1] * n[4] + m[3] * n[5] + m[5],
];

const appliquer = (m: Matrice, x: number, y: number) => ({ x: m[0] * x + m[2] * y + m[4], y: m[1] * x + m[3] * y + m[5] });

const POLICES: Record<string, string> = {
  TimesNewRomanPS: "Times New Roman",
  TimesNewRoman: "Times New Roman",
  Times: "Times New Roman",
  ArialMT: "Arial",
  Helvetica: "Arial",
  Courier: "Courier New",
  CourierNewPS: "Courier New",
};

/** « BCDEEE+Calibri-BoldItalic » → « Calibri ». */
export function nomPolice(nom: string): string {
  const base = nom
    .replace(/^[A-Z]{6}\+/, "")
    .replace(/[-,_ ](Bold|Italic|Oblique|Regular|Light|Medium|Semi|Demi|Black|Roman|Book|MT|PS).*$/i, "")
    .replace(/MT$/, "");
  if (POLICES[base]) return POLICES[base];
  // « SegoeUI » → « Segoe UI »
  return base.replace(/([a-z])([A-Z])/g, "$1 $2").trim();
}

/** Objet partagé par pdf.js (police, image) : attend qu'il soit prêt, sans rester bloqué. */
function objet<T>(page: PDFPageProxy, id: string): Promise<T | null> {
  const reserve = id.startsWith("g_") ? page.commonObjs : page.objs;
  return new Promise((ok) => {
    const minuterie = setTimeout(() => ok(null), 10_000);
    reserve.get(id, (valeur: T | null) => {
      clearTimeout(minuterie);
      ok(valeur);
    });
  });
}

/** Traits droits d'un tracé : côtés d'un cadre, ou rectangle si fin qu'il sert de trait. */
function traitsDuTrace(donnees: ArrayLike<number>, m: Matrice, rempli: boolean): Trait[] {
  const EPAISSEUR = 2.5;
  const segments: Trait[] = [];
  const ajouter = (a: { x: number; y: number }, b: { x: number; y: number }) => {
    if (Math.abs(a.y - b.y) < 0.6 && Math.abs(a.x - b.x) > 3) {
      const y = (a.y + b.y) / 2;
      segments.push({ x1: Math.min(a.x, b.x), x2: Math.max(a.x, b.x), y1: y, y2: y });
    } else if (Math.abs(a.x - b.x) < 0.6 && Math.abs(a.y - b.y) > 3) {
      const x = (a.x + b.x) / 2;
      segments.push({ x1: x, x2: x, y1: Math.min(a.y, b.y), y2: Math.max(a.y, b.y) });
    }
  };
  let points: { x: number; y: number }[] = [];
  let courbe = false;
  const terminer = () => {
    if (points.length > 1 && !courbe) {
      if (rempli) {
        // Un aplat n'est un trait que s'il est très fin (c'est ainsi que Word dessine ses bordures)
        const xs = points.map((p) => p.x);
        const ys = points.map((p) => p.y);
        const [x1, x2, y1, y2] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)];
        if (y2 - y1 <= EPAISSEUR && x2 - x1 > 3) ajouter({ x: x1, y: (y1 + y2) / 2 }, { x: x2, y: (y1 + y2) / 2 });
        else if (x2 - x1 <= EPAISSEUR && y2 - y1 > 3) ajouter({ x: (x1 + x2) / 2, y: y1 }, { x: (x1 + x2) / 2, y: y2 });
      } else {
        for (let i = 1; i < points.length; i++) ajouter(points[i - 1], points[i]);
      }
    }
    points = [];
    courbe = false;
  };
  // Codes du tracé dans pdf.js : 0 déplacer, 1 ligne, 2 et 3 courbes, 4 fermer
  for (let i = 0; i < donnees.length; ) {
    const code = donnees[i++];
    if (code === 0) {
      terminer();
      points.push(appliquer(m, donnees[i], donnees[i + 1]));
      i += 2;
    } else if (code === 1) {
      points.push(appliquer(m, donnees[i], donnees[i + 1]));
      i += 2;
    } else if (code === 2 || code === 3) {
      courbe = true;
      i += code === 2 ? 6 : 4;
    } else if (code === 4) {
      if (points.length > 0) points.push(points[0]);
    } else {
      break;
    }
  }
  terminer();
  return segments;
}

async function lirePage(page: PDFPageProxy, { ops, encoderImage }: Outils): Promise<PageLue> {
  const vue = page.getViewport({ scale: 1 });
  const base = vue.transform as Matrice;
  // La liste des opérations charge aussi les polices, dont le nom dit si elles sont grasses ou italiques
  const operations = await page.getOperatorList();
  const contenu = await page.getTextContent();

  const traits: Trait[] = [];
  const placements: { id: string | null; image: ImagePdf | null; m: Matrice }[] = [];
  let m: Matrice = base;
  const pile: Matrice[] = [];
  const remplissages = [ops.fill, ops.eoFill];
  const contours = [ops.stroke, ops.closeStroke, ops.fillStroke, ops.eoFillStroke, ops.closeFillStroke, ops.closeEOFillStroke];
  operations.fnArray.forEach((fonction, i) => {
    const args = operations.argsArray[i];
    if (fonction === ops.save) pile.push(m);
    else if (fonction === ops.restore) m = pile.pop() ?? base;
    else if (fonction === ops.transform) m = multiplier(m, args as Matrice);
    else if (fonction === ops.paintFormXObjectBegin) {
      pile.push(m);
      if (args?.[0]) m = multiplier(m, args[0] as Matrice);
    } else if (fonction === ops.paintFormXObjectEnd) m = pile.pop() ?? base;
    else if (fonction === ops.constructPath) {
      const donnees = args?.[1]?.[0] as ArrayLike<number> | undefined;
      const rempli = remplissages.includes(args?.[0]);
      if (donnees && typeof donnees.length === "number" && (rempli || contours.includes(args[0]))) {
        traits.push(...traitsDuTrace(donnees, m, rempli));
      }
    } else if (fonction === ops.paintImageXObject) placements.push({ id: args[0], image: null, m });
    else if (fonction === ops.paintInlineImageXObject) placements.push({ id: null, image: args[0], m });
  });

  // --- Textes ---
  const polices = new Map<string, { police: string; gras: boolean; italique: boolean }>();
  const textes: Texte[] = [];
  for (const item of contenu.items) {
    if (!("str" in item) || item.str.trim() === "") continue;
    let police = polices.get(item.fontName);
    if (!police) {
      const details = await objet<{ name?: string; bold?: boolean; black?: boolean; italic?: boolean }>(page, item.fontName);
      const nom = details?.name ?? "";
      police = {
        police: nomPolice(nom),
        gras: !!details?.bold || !!details?.black || /bold|black|heavy|semibold|demi/i.test(nom),
        italique: !!details?.italic || /italic|oblique/i.test(nom),
      };
      polices.set(item.fontName, police);
    }
    const t = multiplier(base, item.transform as Matrice);
    // Texte vertical (tranche, filigrane) : il casserait les lignes
    if (Math.abs(t[1]) > Math.abs(t[0])) continue;
    const taille = Math.round(Math.hypot(t[2], t[3]) * 2) / 2;
    if (taille < 1) continue;
    textes.push({ texte: item.str, x: t[4], y: t[5], largeur: item.width, taille, souligne: false, ...police });
  }

  // --- Images ---
  const images: ImagePlacee[] = [];
  const longueurTexte = textes.reduce((n, t) => n + t.texte.length, 0);
  for (const { id, image, m } of placements) {
    const coins = [appliquer(m, 0, 0), appliquer(m, 1, 0), appliquer(m, 0, 1), appliquer(m, 1, 1)];
    const x = Math.min(...coins.map((c) => c.x));
    const y = Math.min(...coins.map((c) => c.y));
    const largeur = Math.max(...coins.map((c) => c.x)) - x;
    const hauteur = Math.max(...coins.map((c) => c.y)) - y;
    if (largeur < 8 || hauteur < 8) continue;
    // Image de fond, ou page scannée dont le texte a déjà été reconnu : c'est le texte qui compte
    if (longueurTexte > 60 && largeur * hauteur > vue.width * vue.height * 0.8) continue;
    const source = image ?? (await objet<ImagePdf>(page, id!));
    const donnees = source ? await encoderImage(source) : null;
    if (donnees) images.push({ x, y, largeur, hauteur, donnees });
  }

  return { numero: page.pageNumber, largeur: vue.width, hauteur: vue.height, textes, traits, images };
}

// --- 2. Tableaux ---

interface Grille {
  xs: number[];
  ys: number[];
  traits: Trait[];
}

const TOLERANCE = 3;

/** Valeurs proches regroupées, triées. */
function regrouper(valeurs: number[]): number[] {
  const groupes: number[][] = [];
  for (const v of [...valeurs].sort((a, b) => a - b)) {
    const dernier = groupes[groupes.length - 1];
    if (dernier && v - dernier[dernier.length - 1] <= TOLERANCE) dernier.push(v);
    else groupes.push([v]);
  }
  return groupes.map((g) => g.reduce((a, b) => a + b, 0) / g.length);
}

/** Traits qui se touchent = un même tableau, s'ils dessinent au moins deux cases. */
export function trouverTableaux(traits: Trait[]): Grille[] {
  // Un dessin très chargé (plan, graphique) n'est pas un tableau
  if (traits.length > 4000) return [];
  const parent = traits.map((_, i) => i);
  const racine = (i: number): number => {
    while (parent[i] !== i) i = parent[i] = parent[parent[i]];
    return i;
  };
  const touche = (a: Trait, b: Trait) =>
    a.x1 - TOLERANCE <= b.x2 && b.x1 - TOLERANCE <= a.x2 && a.y1 - TOLERANCE <= b.y2 && b.y1 - TOLERANCE <= a.y2;
  for (let i = 0; i < traits.length; i++) {
    for (let j = i + 1; j < traits.length; j++) if (touche(traits[i], traits[j])) parent[racine(i)] = racine(j);
  }
  const groupes = new Map<number, Trait[]>();
  traits.forEach((t, i) => groupes.set(racine(i), [...(groupes.get(racine(i)) ?? []), t]));
  const grilles: Grille[] = [];
  for (const groupe of groupes.values()) {
    const xs = regrouper(groupe.filter((t) => t.x1 === t.x2).map((t) => t.x1));
    const ys = regrouper(groupe.filter((t) => t.y1 === t.y2).map((t) => t.y1));
    const cases = (xs.length - 1) * (ys.length - 1);
    if (xs.length >= 2 && ys.length >= 2 && cases >= 2 && cases <= 5000) grilles.push({ xs, ys, traits: groupe });
  }
  return grilles;
}

/** Vrai si un trait sépare les deux cases de part et d'autre de ce point. */
function separe(traits: Trait[], vertical: boolean, position: number, milieu: number): boolean {
  return traits.some((t) =>
    vertical
      ? t.x1 === t.x2 && Math.abs(t.x1 - position) <= TOLERANCE && t.y1 - 1 <= milieu && milieu <= t.y2 + 1
      : t.y1 === t.y2 && Math.abs(t.y1 - position) <= TOLERANCE && t.x1 - 1 <= milieu && milieu <= t.x2 + 1,
  );
}

function construireTableau(grille: Grille, textes: Texte[], contexte: Contexte): Bloc {
  const { xs, ys, traits } = grille;
  const milieu = (v: number[], i: number) => (v[i] + v[i + 1]) / 2;
  const nbColonnes = xs.length - 1;
  const nbLignes = ys.length - 1;
  // Pour chaque case : la case de départ de sa fusion horizontale, puis verticale
  const lignes = Array.from({ length: nbLignes }, (_, l) => {
    const cellules: (Cellule & { c: number })[] = [];
    for (let c = 0; c < nbColonnes; ) {
      let fin = c + 1;
      while (fin < nbColonnes && !separe(traits, true, xs[fin], milieu(ys, l))) fin++;
      cellules.push({ c, etendue: fin - c, paragraphes: [] });
      c = fin;
    }
    return { hauteur: ys[l + 1] - ys[l], cellules };
  });
  const contenu = (l1: number, l2: number, c: number, etendue: number) =>
    textes.filter((t) => {
      const [x, y] = [t.x + t.largeur / 2, t.y - t.taille * 0.3];
      return x >= xs[c] && x < xs[c + etendue] && y >= ys[l1] && y < ys[l2];
    });
  lignes.forEach((ligne, l) => {
    for (const cellule of ligne.cellules) {
      if (cellule.fusion === "suite") continue;
      // Fusion verticale : pas de trait en dessous, et une case de même largeur
      let fin = l + 1;
      while (fin < nbLignes && !separe(traits, false, ys[fin], (xs[cellule.c] + xs[cellule.c + cellule.etendue]) / 2)) {
        const dessous = lignes[fin].cellules.find((d) => d.c === cellule.c && d.etendue === cellule.etendue);
        if (!dessous) break;
        dessous.fusion = "suite";
        fin++;
      }
      if (fin > l + 1) cellule.fusion = "debut";
      const limites = { gauche: xs[cellule.c] + 3.5, droite: xs[cellule.c + cellule.etendue] - 3.5 };
      cellule.paragraphes = paragraphes(enLignes(contenu(l, fin, cellule.c, cellule.etendue)), limites, contexte, true);
    }
  });
  return {
    type: "tableau",
    retrait: xs[0] - contexte.gauche,
    colonnes: xs.slice(1).map((x, i) => x - xs[i]),
    lignes: lignes.map((l) => ({
      hauteur: l.hauteur,
      cellules: l.cellules.map(({ etendue, fusion, paragraphes }) => ({ etendue, fusion, paragraphes })),
    })),
  };
}

// --- 3. Lignes, colonnes et paragraphes ---

interface Contexte {
  /** Marge de gauche de la page : les retraits se mesurent à partir d'elle. */
  gauche: number;
  tailleCourante: number;
  /** Tailles de titre, de la plus grande à la plus petite. */
  titres: number[];
  /** Mots du document, pour décider si un tiret de fin de ligne est une césure. */
  mots: Set<string>;
}

/** Regroupe les textes de même ligne de base (avec les exposants et indices). */
function enLignes(textes: Texte[]): Ligne[] {
  const lignes: Ligne[] = [];
  for (const t of [...textes].sort((a, b) => a.y - b.y || a.x - b.x)) {
    const ligne = lignes.findLast((l) => Math.abs(l.y - t.y) < Math.max(l.taille, t.taille) * 0.4);
    if (ligne) {
      ligne.textes.push(t);
      if (t.taille > ligne.taille) [ligne.taille, ligne.y] = [t.taille, t.y];
    } else {
      lignes.push({ textes: [t], x: 0, droite: 0, y: t.y, taille: t.taille });
    }
  }
  for (const l of lignes) {
    l.textes.sort((a, b) => a.x - b.x);
    l.x = l.textes[0].x;
    l.droite = Math.max(...l.textes.map((t) => t.x + t.largeur));
  }
  return lignes.sort((a, b) => a.y - b.y);
}

interface Zone {
  textes: Texte[];
  gauche: number;
  droite: number;
  /** Vrai si la zone est l'une des colonnes d'un texte, et non un texte sur toute la largeur. */
  colonne: boolean;
}

/** Bord droit commun à la plupart des lignes : celui d'un texte justifié, même étroit. */
function bordCommun(zone: Zone): boolean {
  const lignes = enLignes(zone.textes);
  const alignees = lignes.filter((l) => zone.droite - l.droite < 2).length;
  return alignees >= 3 && alignees >= lignes.length * 0.6;
}

/**
 * Sépare un texte mis en colonnes (article, brochure) : cherche une gouttière blanche verticale
 * que ne traverse aucun texte sur plusieurs lignes d'affilée. Renvoie les zones dans l'ordre de lecture.
 */
function decouperColonnes(textes: Texte[], profondeur = 0, colonne = false): Zone[] {
  if (textes.length === 0) return [];
  const zone: Zone = {
    textes,
    gauche: Math.min(...textes.map((t) => t.x)),
    droite: Math.max(...textes.map((t) => t.x + t.largeur)),
    colonne,
  };
  const lignes = enLignes(textes);
  if (profondeur > 2 || lignes.length < 8) return [zone];

  let meilleure: { debut: number; fin: number; x: number } | null = null;
  const largeur = zone.droite - zone.gauche;
  for (let x = zone.gauche + largeur * 0.2; x <= zone.droite - largeur * 0.2; x += 3) {
    const libre = (l: Ligne) => l.textes.every((t) => t.x >= x + 5 || t.x + t.largeur <= x - 5);
    for (let i = 0; i < lignes.length; ) {
      if (!libre(lignes[i])) {
        i++;
        continue;
      }
      let j = i;
      let aGauche = 0;
      let aDroite = 0;
      let largeurGauche = 0;
      let largeurDroite = 0;
      while (j < lignes.length && libre(lignes[j])) {
        const g = lignes[j].textes.filter((t) => t.x < x);
        const d = lignes[j].textes.filter((t) => t.x >= x);
        if (g.length) aGauche++;
        if (d.length) aDroite++;
        largeurGauche += g.reduce((s, t) => s + t.largeur, 0);
        largeurDroite += d.reduce((s, t) => s + t.largeur, 0);
        j++;
      }
      const nombre = j - i;
      // De vraies colonnes de texte sont hautes et bien remplies ; sinon ce sont des valeurs alignées.
      // Chaque côté se mesure sur ses propres lignes : elles sont rarement à la même hauteur des deux côtés.
      const pleines =
        largeurGauche > aGauche * (x - zone.gauche) * 0.6 && largeurDroite > aDroite * (zone.droite - x) * 0.6;
      if (aGauche >= 6 && aDroite >= 6 && pleines) {
        if (!meilleure || nombre > meilleure.fin - meilleure.debut) meilleure = { debut: i, fin: j, x };
      }
      i = j;
    }
  }
  if (!meilleure) return [zone];
  const { debut, fin, x } = meilleure;
  const milieu = lignes.slice(debut, fin).flatMap((l) => l.textes);
  const suite = (t: Texte[], dansColonne = colonne) => decouperColonnes(t, profondeur + 1, dansColonne);
  return [
    ...suite(lignes.slice(0, debut).flatMap((l) => l.textes)),
    ...suite(milieu.filter((t) => t.x < x), true),
    ...suite(milieu.filter((t) => t.x >= x), true),
    ...suite(lignes.slice(fin).flatMap((l) => l.textes)),
  ];
}

const PUCE = /^[•·▪▫◦‣○●■□➢✓❖\uF000-\uF0FF]\s*|^[-–—*]\s+/;
const NUMERO = /^(\(?\d{1,3}[.)]|\(?[a-zA-Z][.)]|[ivxIVX]{1,5}[.)])(\s|$)/;

const texteDe = (l: Ligne) => l.textes.map((t) => t.texte).join(" ").trim();

/** Début de ligne qui annonce un élément de liste. */
function debutDeListe(l: Ligne): "puce" | "numero" | null {
  const texte = texteDe(l);
  if (PUCE.test(texte) || /^[•·▪o]$/.test(l.textes[0].texte.trim()) && l.textes.length > 1) return "puce";
  return NUMERO.test(texte) ? "numero" : null;
}

function paragraphes(
  lignes: Ligne[],
  limites: { gauche: number; droite: number },
  contexte: Contexte,
  dansTableau = false,
): (Paragraphe & { y: number; bas: number; pleine: boolean })[] {
  // 1. Regrouper les lignes qui se suivent dans un même paragraphe
  const groupes: Ligne[][] = [];
  for (const ligne of lignes) {
    const groupe = groupes[groupes.length - 1];
    const precedente = groupe?.[groupe.length - 1];
    const memeParagraphe = (() => {
      if (!precedente || debutDeListe(ligne)) return false;
      if (Math.abs(ligne.taille - precedente.taille) > precedente.taille * 0.12) return false;
      const ecart = ligne.y - precedente.y;
      if (ecart > precedente.taille * 1.95) return false;
      // L'écart augmente nettement : nouveau paragraphe
      if (groupe.length > 1 && ecart > (precedente.y - groupe[groupe.length - 2].y) * 1.2) return false;
      const gras = (l: Ligne) => l.textes.every((t) => t.gras);
      if (gras(ligne) !== gras(precedente) && ligne.textes.every((t) => t.gras) !== groupe[0].textes.some((t) => t.gras)) return false;
      // La ligne précédente avait la place pour le premier mot de celle-ci : retour à la ligne voulu
      const premier = ligne.textes[0];
      const mot = premier.texte.trim().split(/\s/)[0].length;
      const largeurMot = (premier.largeur / Math.max(1, premier.texte.length)) * mot;
      const centree = Math.abs(ligne.x + ligne.droite - limites.gauche - limites.droite) < 6 && ligne.x > limites.gauche + 10;
      if (!centree && precedente.droite + largeurMot + precedente.taille * 0.6 < limites.droite) return false;
      // Première ligne en retrait : c'est un nouveau paragraphe
      const repere = groupe.length > 1 ? precedente.x : Math.min(precedente.x, limites.gauche);
      if (!centree && !debutDeListe(groupe[0]) && ligne.x > repere + ligne.taille * 0.8) return false;
      return true;
    })();
    if (memeParagraphe) groupe.push(ligne);
    else groupes.push([ligne]);
  }

  // 2. Déduire la mise en forme de chaque groupe
  let bas = NaN;
  return groupes.map((groupe) => {
    const premiere = groupe[0];
    const derniere = groupe[groupe.length - 1];
    const liste = debutDeListe(premiere);
    const interligne = groupe.length > 1 ? (derniere.y - premiere.y) / (groupe.length - 1) : 0;
    const hautNormal = interligne || premiere.taille * 1.22;
    const avant = Number.isNaN(bas) ? 0 : Math.max(0, premiere.y - bas - hautNormal);
    bas = derniere.y;

    const largeurZone = limites.droite - limites.gauche;
    const milieu = (limites.gauche + limites.droite) / 2;
    const centre = groupe.every((l) => Math.abs((l.x + l.droite) / 2 - milieu) < Math.max(3, largeurZone * 0.012));
    const enRetrait = groupe.some((l) => l.x > limites.gauche + 8);
    let alignement: Paragraphe["alignement"] = "gauche";
    if (!liste && enRetrait && centre && groupe.every((l) => l.droite < limites.droite - 6)) alignement = "centre";
    else if (!liste && groupe.every((l) => l.x > limites.gauche + largeurZone * 0.25 && Math.abs(l.droite - limites.droite) < 3)) alignement = "droite";
    else if (groupe.length >= 3 && groupe.slice(0, -1).every((l) => Math.abs(l.droite - limites.droite) < 2)) alignement = "justifie";

    const morceaux = assembler(groupe, contexte);
    let retrait = 0;
    let premiereLigne = 0;
    let taquets: number[] = [];
    const origine = dansTableau ? limites.gauche : contexte.gauche;
    if (alignement === "gauche" || alignement === "justifie") {
      const suite = groupe.length > 1 ? Math.min(...groupe.slice(1).map((l) => l.x)) : premiere.x;
      retrait = Math.max(0, suite - origine);
      premiereLigne = premiere.x - suite;
      if (Math.abs(premiereLigne) < 1.5) premiereLigne = 0;
      if (retrait < 1.5) retrait = 0;
    }
    if (liste) {
      // Le texte de l'élément commence après la puce ou le numéro
      const apres = premiere.textes[0].texte.trim().length <= 4 && premiere.textes[1] ? premiere.textes[1].x : premiere.x + premiere.taille * 1.6;
      retrait = Math.max(0, (groupe.length > 1 ? Math.max(groupe[1].x, premiere.x + 6) : apres) - origine);
      premiereLigne = premiere.x - origine - retrait;
      if (liste === "puce") {
        const debut = morceaux[0];
        debut.texte = debut.texte.replace(/^\s*(?:[•·▪▫◦‣○●■□➢✓❖\uF000-\uF0FF*–—-]|o(?=[\s\t]))[\s\t]*/u, "");
        if (morceaux.length > 1 && debut.texte === "") morceaux.shift();
        if (morceaux[0]) morceaux[0].texte = morceaux[0].texte.trimStart();
      } else if (morceaux[0]) {
        morceaux[0].texte = morceaux[0].texte.replace(/^(\S+)[\s\t]+/, "$1\t");
      }
    } else if (groupe.length === 1 && morceaux.some((m) => m.texte.includes("\t"))) {
      taquets = trous(premiere).map((x) => x - origine);
    }

    const longueur = morceaux.reduce((n, m) => n + m.texte.length, 0);
    const rang = contexte.titres.indexOf(premiere.taille);
    const titre = !dansTableau && !liste && rang >= 0 && groupe.length <= 3 && longueur < 200 ? Math.min(3, rang + 1) : 0;
    return {
      alignement,
      retrait,
      premiereLigne,
      avant,
      interligne: titre ? 0 : interligne,
      titre,
      puce: liste === "puce",
      taquets,
      morceaux,
      y: premiere.y - premiere.taille,
      bas: derniere.y,
      pleine: derniere.droite > limites.droite - derniere.taille * 4,
    };
  });
}

/** Blanc entre deux textes qui correspond à une tabulation plutôt qu'à une espace. */
const estTrou = (a: Texte, b: Texte) => b.x - (a.x + a.largeur) > Math.max(a.taille, b.taille) * 1.8;

/** Positions des textes placés après un grand blanc. */
function trous(ligne: Ligne): number[] {
  return ligne.textes.slice(1).filter((t, i) => estTrou(ligne.textes[i], t)).map((t) => t.x);
}

/** Texte d'un paragraphe, découpé en morceaux de même apparence. */
function assembler(lignes: Ligne[], contexte: Contexte): Morceau[] {
  const morceaux: Morceau[] = [];
  const ajouter = (texte: string, t: Texte) => {
    const dernier = morceaux[morceaux.length - 1];
    const { police, taille, gras, italique, souligne } = t;
    if (dernier && dernier.police === police && dernier.taille === taille && dernier.gras === gras && dernier.italique === italique && dernier.souligne === souligne) {
      dernier.texte += texte;
    } else {
      morceaux.push({ texte, police, taille, gras, italique, souligne });
    }
  };
  /** Ajoute une séparation, sauf si le texte en contient déjà une. */
  const separer = (separation: string) => {
    const dernier = morceaux[morceaux.length - 1];
    if (dernier && (separation === "\t" || !/\s$/.test(dernier.texte))) dernier.texte = dernier.texte.trimEnd() + separation;
  };
  lignes.forEach((ligne, i) => {
    ligne.textes.forEach((t, j) => {
      let texte = t.texte.replace(/\s+/g, " ");
      if (j > 0) {
        const precedent = ligne.textes[j - 1];
        const blanc = t.x - (precedent.x + precedent.largeur);
        if (estTrou(precedent, t)) {
          separer("\t");
          texte = texte.trimStart();
        } else if (blanc > Math.min(t.taille, precedent.taille) * 0.12 && !texte.startsWith(" ")) separer(" ");
      } else if (i > 0) {
        texte = texte.trimStart();
        const dernier = morceaux[morceaux.length - 1];
        const coupure = dernier?.texte.trimEnd().match(/(\p{L}+)[-\u00AD]$/u);
        const suite = texte.match(/^\p{Ll}+/u);
        if (coupure && suite) {
          // Césure de fin de ligne si le mot entier existe ailleurs, sinon vrai trait d'union (« peut-être »)
          dernier.texte = dernier.texte.trimEnd();
          const entier = (coupure[1] + suite[0]).toLowerCase();
          if (dernier.texte.endsWith("\u00AD") || contexte.mots.has(entier)) dernier.texte = dernier.texte.slice(0, -1);
        } else {
          separer(" ");
        }
      }
      ajouter(texte, t);
    });
  });
  const dernier = morceaux[morceaux.length - 1];
  if (dernier) dernier.texte = dernier.texte.trimEnd();
  return morceaux;
}

/** Marque les textes soulignés, et renvoie les traits qui restent. */
function reconnaitreSoulignes(page: PageLue): Trait[] {
  const enTableau = new Set(trouverTableaux(page.traits).flatMap((g) => g.traits));
  return page.traits.filter((trait) => {
    if (enTableau.has(trait) || trait.y1 !== trait.y2) return true;
    let utilise = false;
    for (const t of page.textes) {
      const sous = trait.y1 - t.y;
      const commun = Math.min(trait.x2, t.x + t.largeur) - Math.max(trait.x1, t.x);
      if (sous > -0.5 && sous < t.taille * 0.3 && commun > t.largeur * 0.7) t.souligne = utilise = true;
    }
    return !utilise;
  });
}

// --- 4. En-têtes et pieds de page ---

/** Repère les lignes répétées en haut et en bas des pages, les retire et en renvoie un exemplaire. */
function extraireBandeaux(pages: PageLue[]): { haut: { lignes: Ligne[]; page: PageLue } | null; bas: { lignes: Ligne[]; page: PageLue } | null } {
  if (pages.length < 2) return { haut: null, bas: null };
  const cle = (l: Ligne) => `${texteDe(l).replace(/\d+/g, "#")}|${Math.round(l.y / 4)}`;
  const chercher = (dansLaBande: (l: Ligne, p: PageLue) => boolean) => {
    const parPage = pages.map((p) => enLignes(p.textes).filter((l) => dansLaBande(l, p)));
    const nombre = new Map<string, number>();
    for (const lignes of parPage) for (const c of new Set(lignes.map(cle))) nombre.set(c, (nombre.get(c) ?? 0) + 1);
    // Présente sur plus de la moitié des pages (la première page en est souvent dépourvue)
    const seuil = Math.max(2, Math.ceil((pages.length - 1) * 0.6));
    const repetee = (l: Ligne) => (nombre.get(cle(l)) ?? 0) >= seuil;
    let modele: { lignes: Ligne[]; page: PageLue } | null = null;
    pages.forEach((page, i) => {
      const lignes = parPage[i].filter(repetee);
      if (lignes.length === 0) return;
      if (!modele || lignes.length > modele.lignes.length) modele = { lignes, page };
      const aRetirer = new Set(lignes.flatMap((l) => l.textes));
      page.textes = page.textes.filter((t) => !aRetirer.has(t));
    });
    return modele as { lignes: Ligne[]; page: PageLue } | null;
  };
  return {
    haut: chercher((l, p) => l.y < p.hauteur * 0.1),
    bas: chercher((l, p) => l.y > p.hauteur * 0.9),
  };
}

/** Transforme un bandeau en paragraphes ; le numéro de la page devient un champ mis à jour par Word. */
function construireBandeau(bandeau: { lignes: Ligne[]; page: PageLue } | null, contexte: Contexte, droite: number): Paragraphe[] {
  if (!bandeau) return [];
  const numero = String(bandeau.page.numero);
  return paragraphes(bandeau.lignes, { gauche: contexte.gauche, droite }, { ...contexte, titres: [] }).map((p) => {
    let trouve = false;
    p.morceaux = p.morceaux.flatMap((m) => {
      const partie = trouve ? null : m.texte.match(new RegExp(`^(.*?)(?<!\\d)${numero}(?!\\d)(.*)$`));
      if (!partie) return [m];
      trouve = true;
      return [{ ...m, texte: partie[1] }, { ...m, texte: "", numeroPage: true }, { ...m, texte: partie[2] }].filter((n) => n.texte || n.numeroPage);
    });
    return p;
  });
}

// --- Assemblage ---

/** Valeur la plus présente, pondérée par le nombre de caractères. */
function dominante<T>(textes: Texte[], valeur: (t: Texte) => T, defaut: T): T {
  const poids = new Map<T, number>();
  for (const t of textes) poids.set(valeur(t), (poids.get(valeur(t)) ?? 0) + t.texte.length);
  return [...poids].sort((a, b) => b[1] - a[1])[0]?.[0] ?? defaut;
}

/**
 * Reconstitue le document. `onprogression` reçoit le nombre de pages lues ;
 * `annule()` permet d'arrêter en cours de route.
 */
export async function reconstruire(
  pdf: PDFDocumentProxy,
  outils: Outils,
  onprogression: (pages: number) => void = () => {},
  annule: () => boolean = () => false,
): Promise<DocumentReconstruit> {
  const pages: PageLue[] = [];
  for (let n = 1; n <= pdf.numPages; n++) {
    if (annule()) throw "Annulé";
    const page = await pdf.getPage(n);
    pages.push(await lirePage(page, outils));
    page.cleanup();
    onprogression(n);
  }

  for (const page of pages) page.traits = reconnaitreSoulignes(page);
  const bandeaux = extraireBandeaux(pages);

  const tous = pages.flatMap((p) => p.textes);
  const tailleCourante = dominante(tous, (t) => t.taille, 11);
  // Titres : textes nettement plus grands que le texte courant
  const titres = [...new Set(tous.map((t) => t.taille).filter((t) => t >= tailleCourante * 1.15))].sort((a, b) => b - a);
  const mots = new Set(tous.flatMap((t) => t.texte.toLowerCase().match(/\p{L}{4,}/gu) ?? []));

  const sections: Section[] = [];
  let contexte: Contexte = { gauche: 72, tailleCourante, titres, mots };
  let droiteBandeau = 0;
  /** Dernier paragraphe de la page précédente, s'il peut se poursuivre sur la suivante. */
  let enSuspens: (Paragraphe & { pleine?: boolean }) | null = null;

  for (let debut = 0; debut < pages.length; ) {
    // Pages consécutives de mêmes dimensions = une section, avec des marges communes
    let fin = debut + 1;
    const meme = (p: PageLue) => Math.abs(p.largeur - pages[debut].largeur) < 2 && Math.abs(p.hauteur - pages[debut].hauteur) < 2;
    while (fin < pages.length && meme(pages[fin])) fin++;
    const groupe = pages.slice(debut, fin);
    debut = fin;
    const { largeur, hauteur } = groupe[0];
    const gauches = groupe.flatMap((p) => [...p.textes.map((t) => t.x), ...p.images.map((i) => i.x), ...trouverTableaux(p.traits).map((g) => g.xs[0])]);
    const droites = groupe.flatMap((p) => [...p.textes.map((t) => t.x + t.largeur), ...p.images.map((i) => i.x + i.largeur)]);
    const hauts = groupe.flatMap((p) => [...p.textes.map((t) => t.y - t.taille), ...p.images.map((i) => i.y)]);
    const bas = groupe.flatMap((p) => [...p.textes.map((t) => t.y + t.taille * 0.3), ...p.images.map((i) => i.y + i.hauteur)]);
    const borner = (v: number, max: number) => (Number.isFinite(v) ? Math.max(0, Math.min(v, max)) : 72);
    const marges = {
      gauche: borner(Math.min(...gauches), largeur * 0.4),
      droite: borner(largeur - Math.max(...droites), largeur * 0.4),
      haut: borner(Math.min(...hauts), hauteur * 0.4),
      // Un peu de mou en bas : un texte légèrement plus haut dans Word ne déborde pas sur une page de plus
      bas: Math.max(0, borner(hauteur - Math.max(...bas), hauteur * 0.4) - 20),
    };
    // Le bord droit d'un texte non justifié est irrégulier : la vraie marge est plutôt symétrique
    marges.droite = Math.min(marges.droite, Math.max(marges.gauche, 28));
    contexte = { ...contexte, gauche: marges.gauche };
    const droite = largeur - marges.droite;
    droiteBandeau ||= droite;

    const blocs: Bloc[] = [];
    groupe.forEach((page, indice) => {
      const place = contenuDePage(page, contexte, droite);
      if (place.length === 0) return;
      const premier = place[0];
      // Une phrase coupée par le changement de page est recollée
      if (enSuspens && indice > 0 && premier.type === "paragraphe" && !premier.titre && !premier.puce && enSuspens.morceaux.length > 0) {
        const debutTexte = premier.morceaux[0]?.texte ?? "";
        if (enSuspens.pleine && /^[\p{Ll}(«"]/u.test(debutTexte) && !/[.!?:;]$/.test(enSuspens.morceaux[enSuspens.morceaux.length - 1].texte)) {
          enSuspens.morceaux[enSuspens.morceaux.length - 1].texte += " ";
          enSuspens.morceaux.push(...premier.morceaux);
          place.shift();
        } else premier.sautDePage = true;
      } else if (indice > 0) premier.sautDePage = true;
      const dernier = place[place.length - 1];
      if (dernier) enSuspens = dernier.type === "paragraphe" ? dernier : null;
      blocs.push(...place);
    });
    enSuspens = null;
    sections.push({ largeur, hauteur, marges, blocs });
  }

  // Les bandeaux occupent la marge : leurs retraits se mesurent depuis celle de la première section
  const contexteBandeau = { ...contexte, gauche: sections[0]?.marges.gauche ?? 72 };
  return {
    tailleCourante,
    police: dominante(tous, (t) => t.police, "Calibri"),
    sections,
    enTete: construireBandeau(bandeaux.haut, contexteBandeau, droiteBandeau),
    pied: construireBandeau(bandeaux.bas, contexteBandeau, droiteBandeau),
  };
}

/** Blocs d'une page, dans l'ordre de lecture. */
function contenuDePage(page: PageLue, contexte: Contexte, droite: number): Bloc[] {
  // Tableaux et images coupent la page en bandes horizontales ; le texte est analysé bande par bande
  type Obstacle = { haut: number; bas: number; bloc: (avant: number) => Bloc };
  const obstacles: Obstacle[] = [];
  let textes = page.textes;
  for (const grille of trouverTableaux(page.traits)) {
    const { xs, ys } = grille;
    const dedans = (t: Texte) => {
      const [x, y] = [t.x + t.largeur / 2, t.y - t.taille * 0.3];
      return x >= xs[0] && x <= xs[xs.length - 1] && y >= ys[0] && y <= ys[ys.length - 1];
    };
    const contenu = textes.filter(dedans);
    // Un quadrillage vide est un dessin, pas un tableau
    if (contenu.length === 0) continue;
    textes = textes.filter((t) => !dedans(t));
    obstacles.push({ haut: ys[0], bas: ys[ys.length - 1], bloc: () => construireTableau(grille, contenu, contexte) });
  }
  for (const image of page.images) {
    const centre = image.x + image.largeur / 2;
    const milieu = (contexte.gauche + droite) / 2;
    const centree = Math.abs(centre - milieu) < 8 && image.x > contexte.gauche + 8;
    const utile = Math.max(36, droite - contexte.gauche);
    const echelle = Math.min(1, utile / image.largeur);
    obstacles.push({
      haut: image.y,
      bas: image.y + image.hauteur,
      bloc: (avant) => ({
        type: "image",
        donnees: image.donnees,
        largeur: image.largeur * echelle,
        hauteur: image.hauteur * echelle,
        alignement: centree ? "centre" : "gauche",
        retrait: centree ? 0 : Math.max(0, Math.min(image.x - contexte.gauche, utile - image.largeur * echelle)),
        avant,
      }),
    });
  }
  obstacles.sort((a, b) => a.haut - b.haut);

  const blocs: Bloc[] = [];
  let bas = NaN;
  const ajouterTextes = (bande: Texte[]) => {
    for (const zone of decouperColonnes(bande)) {
      // Hors colonnes, on garde les limites de la page, plus sûres que celles du texte
      const limites = zone.colonne
        ? { gauche: zone.gauche, droite: zone.droite }
        : { gauche: contexte.gauche, droite: bordCommun(zone) ? zone.droite : droite };
      const local = zone.colonne ? { ...contexte, gauche: zone.gauche } : contexte;
      paragraphes(enLignes(zone.textes), limites, local).forEach(({ y, bas: fin, ...p }, i) => {
        if (i === 0 && !Number.isNaN(bas) && y > bas) p.avant = Math.min(60, y - bas);
        blocs.push({ type: "paragraphe", ...p });
        bas = fin;
      });
    }
  };
  let reste = textes;
  for (const o of obstacles) {
    // Texte dont la ligne est au-dessus du milieu de l'obstacle, ou de son bord haut s'il est grand
    const limite = Math.min((o.haut + o.bas) / 2, o.haut + 14);
    ajouterTextes(reste.filter((t) => t.y <= limite));
    reste = reste.filter((t) => t.y > limite);
    blocs.push(o.bloc(Number.isNaN(bas) ? 0 : Math.max(0, Math.min(60, o.haut - bas - 3))));
    bas = o.bas;
  }
  ajouterTextes(reste);
  return blocs;
}
