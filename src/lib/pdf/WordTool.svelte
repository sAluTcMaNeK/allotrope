<!--
  Outils « PDF en Word » et « Word en PDF » : même écran, seul le sens change.
  Les deux conversions sont réalisées par Allotrope, sans Microsoft Word ni LibreOffice.
-->
<script lang="ts">
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { revealItemInDir } from "@tauri-apps/plugin-opener";
  import { Check, Folder, Info, LoaderCircle, X } from "@lucide/svelte";
  import ToolLayout from "./ToolLayout.svelte";
  import DepotPdf from "./DepotPdf.svelte";
  import QueueFooter from "../QueueFooter.svelte";
  import { analyserFichiers, formaterTaille } from "../fichiers";
  import { recevoirDepots } from "../depot.svelte";
  import { dossierPour } from "../destination.svelte";
  import { t, tn } from "../i18n.svelte";
  import { EXTENSIONS_DOCUMENT, documentVersPdf, pdfVersWord } from "./pdf";

  interface Props {
    sens: "pdf-vers-word" | "word-vers-pdf";
    onretour: () => void;
  }
  let { sens, onretour }: Props = $props();

  interface Fichier {
    chemin: string;
    nom: string;
    extension: string;
    taille: number;
    etat: "attente" | "encours" | "termine" | "erreur";
    /** Pages lues et nombre total (PDF en Word). */
    pages?: { lues: number; total: number };
    resultat?: { chemin: string; taille: number };
    erreur?: string;
  }

  const versWord = $derived(sens === "pdf-vers-word");
  const extensions = $derived(versWord ? ["pdf"] : [...EXTENSIONS_DOCUMENT]);

  let fichiers = $state<Fichier[]>([]);
  let enCours = $state(false);
  let message = $state<string | null>(null);
  /** Outil refermé : la conversion en cours s'arrête à la page suivante. */
  let ferme = false;

  const aTraiter = $derived(fichiers.filter((f) => f.etat === "attente" || f.etat === "erreur"));

  const libelleBouton = $derived.by(() => {
    if (enCours) return t("Conversion en cours…");
    const n = aTraiter.length;
    if (n === 0) return t("Rien à convertir");
    return versWord
      ? tn(n, "Convertir {n} PDF en Word", "Convertir {n} PDF en Word ").trim()
      : tn(n, "Convertir {n} document en PDF", "Convertir {n} documents en PDF");
  });

  async function ajouter(chemins: string[]) {
    const infos = await analyserFichiers(chemins);
    const acceptes = infos.filter((i) => extensions.includes(i.extension));
    const ignores = infos.length - acceptes.length;
    if (ignores === 0) message = null;
    else if (versWord) {
      message = tn(ignores, "1 fichier ignoré : ce n'est pas un PDF.", "{n} fichiers ignorés : ce ne sont pas des PDF.");
    } else {
      message = tn(
        ignores,
        "1 fichier ignoré : ce n'est pas un document Word (DOCX).",
        "{n} fichiers ignorés : ce ne sont pas des documents Word (DOCX).",
      );
    }
    for (const { chemin, nom, extension, taille } of acceptes) {
      if (!fichiers.some((f) => f.chemin === chemin)) fichiers.push({ chemin, nom, extension, taille, etat: "attente" });
    }
  }

  async function parcourir() {
    const choix = await open({
      multiple: true,
      title: versWord ? t("Choisir les PDF à convertir") : t("Choisir les documents à convertir"),
      filters: [{ name: versWord ? "PDF" : "Word", extensions }],
    });
    if (choix) await ajouter(choix);
  }

  async function convertir(fichier: Fichier) {
    const dossier = await dossierPour(fichier.chemin);
    if (!versWord) return documentVersPdf(fichier.chemin, dossier);
    return pdfVersWord(
      fichier.chemin,
      dossier,
      (lues, total) => (fichier.pages = { lues, total }),
      () => ferme,
    );
  }

  async function lancer() {
    enCours = true;
    for (const fichier of [...aTraiter]) {
      if (ferme) break;
      if (!fichiers.includes(fichier)) continue;
      fichier.etat = "encours";
      fichier.erreur = undefined;
      fichier.pages = undefined;
      try {
        fichier.resultat = await convertir(fichier);
        fichier.etat = "termine";
      } catch (e) {
        fichier.erreur = e instanceof Error ? e.message : String(e);
        fichier.etat = "erreur";
      }
    }
    enCours = false;
  }

  onMount(() => {
    const arret = recevoirDepots(ajouter);
    return () => {
      ferme = true;
      arret();
    };
  });
</script>

<ToolLayout
  titre={versWord ? t("PDF en Word") : t("Word en PDF")}
  description={versWord
    ? t("Transformez un PDF en document Word : texte, titres, tableaux et images redeviennent modifiables.")
    : t("Transformez vos documents Word en PDF, prêts à partager ou à imprimer.")}
  {onretour}
>
  {#if message}
    <p class="message">{message}</p>
  {/if}

  <p class="note">
    <Info size={16} strokeWidth={2.6} />
    {versWord
      ? t("Allotrope reconstitue le document à partir du PDF, sur cet ordinateur. La mise en page peut différer de l'original, surtout si elle est complexe. Un PDF scanné donnera des images, pas du texte modifiable.")
      : t("Conversion réalisée par Allotrope, sans Microsoft Word. De petits écarts de mise en page sont possibles. Un ancien document .doc doit d'abord être enregistré en .docx.")}
  </p>

  {#if fichiers.length === 0}
    <DepotPdf
      titre={versWord ? t("Glissez vos PDF ici") : t("Glissez vos documents ici")}
      aide={versWord
        ? t("Chaque PDF devient un document que vous pourrez modifier.")
        : t("Chaque document devient un PDF, avec sa mise en page.")}
      formats={extensions.map((e) => e.toUpperCase()).join(" · ")}
      onparcourir={parcourir}
    />
  {:else}
    <section class="liste" aria-label={t("Fichiers à convertir")}>
      <h2>{versWord ? "PDF" : t("Documents")} <span class="compte">· {fichiers.length}</span></h2>
      {#each fichiers as fichier, index (fichier.chemin)}
        <div class="ligne" class:en-erreur={fichier.etat === "erreur"}>
          <div class="badge">{fichier.extension.toUpperCase()}</div>
          <div class="infos">
            <div class="nom" title={fichier.chemin}>{fichier.nom}</div>
            {#if fichier.etat === "erreur"}
              <div class="erreur" title={fichier.erreur}>{fichier.erreur}</div>
            {:else if fichier.etat === "termine" && fichier.resultat}
              <div class="meta">
                {formaterTaille(fichier.taille)} → {versWord ? "DOCX" : "PDF"} · {formaterTaille(fichier.resultat.taille)}
              </div>
            {:else}
              <div class="meta">{formaterTaille(fichier.taille)}</div>
            {/if}
          </div>

          {#if fichier.etat === "encours"}
            <div class="etat">
              <span class="rotation"><LoaderCircle size={16} strokeWidth={2.6} /></span>
              {fichier.pages
                ? t("Page {n} sur {total}…", { n: fichier.pages.lues, total: fichier.pages.total })
                : t("Conversion…")}
            </div>
          {:else if fichier.etat === "termine" && fichier.resultat}
            <div class="pastille"><Check size={16} strokeWidth={3} />{t("Terminé")}</div>
            <button
              class="carre"
              aria-label={t("Afficher dans le dossier")}
              onclick={() => fichier.resultat && revealItemInDir(fichier.resultat.chemin)}
            >
              <Folder size={18} strokeWidth={2.4} />
            </button>
          {:else if fichier.etat === "erreur"}
            <div class="etat echec">{t("Échec")}</div>
          {:else}
            <div class="etat">{t("En attente")}</div>
          {/if}

          {#if fichier.etat !== "encours"}
            <button
              class="carre"
              aria-label={t("Retirer {nom}", { nom: fichier.nom })}
              onclick={() => fichiers.splice(index, 1)}
            >
              <X size={18} strokeWidth={2.4} />
            </button>
          {/if}
        </div>
      {/each}
    </section>
    <DepotPdf
      compacte
      titre={versWord ? t("Ajouter d'autres PDF") : t("Ajouter d'autres documents")}
      aide={t("Glissez-les ici ou parcourez vos dossiers.")}
      formats=""
      onparcourir={parcourir}
    />
  {/if}

  {#snippet pied()}
    {#if fichiers.length > 0}
      <QueueFooter libelle={libelleBouton} desactive={enCours || aTraiter.length === 0} onlancer={lancer} />
    {/if}
  {/snippet}
</ToolLayout>

<style>
  .message {
    margin: 0;
    font-size: 13px;
    font-weight: 600;
    color: var(--texte-secondaire);
  }

  .note {
    margin: 0;
    padding: 16px 20px;
    border-radius: 22px;
    border: 2px solid var(--ligne);
    background: var(--surface);
    display: flex;
    align-items: flex-start;
    gap: 10px;
    font-size: 13px;
    font-weight: 600;
    color: var(--texte-secondaire);
    line-height: 1.4;
  }

  .note :global(svg) {
    flex: none;
    margin-top: 1px;
  }

  .liste {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  h2 {
    margin: 0;
    font-size: 18px;
    font-weight: 800;
  }

  .compte {
    color: var(--texte-secondaire);
    font-weight: 700;
  }

  .ligne {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 14px 16px;
    border-radius: 22px;
    border: 2px solid var(--ligne);
    background: var(--surface);
  }

  .ligne.en-erreur {
    border-color: var(--braise);
  }

  .badge {
    width: 48px;
    height: 48px;
    flex: none;
    border-radius: 14px;
    border: 2px solid var(--givre);
    background: var(--famille-document);
    color: var(--abysse);
    font-size: 12px;
    font-weight: 900;
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .infos {
    flex: 1;
    min-width: 0;
  }

  .nom,
  .erreur {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .nom {
    font-size: 15px;
    font-weight: 800;
  }

  .meta {
    font-size: 13px;
    font-weight: 600;
    color: var(--texte-secondaire);
  }

  .erreur {
    font-size: 13px;
    font-weight: 700;
    color: var(--braise);
  }

  .etat {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    font-weight: 700;
    color: var(--texte-secondaire);
    white-space: nowrap;
  }

  .etat.echec {
    color: var(--braise);
  }

  .rotation {
    display: flex;
    animation: tourner 1s linear infinite;
  }

  @keyframes tourner {
    to {
      transform: rotate(360deg);
    }
  }

  .pastille {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 36px;
    padding: 0 14px;
    border-radius: 999px;
    background: var(--menthe-fond);
    color: var(--menthe);
    font-size: 13px;
    font-weight: 800;
    white-space: nowrap;
  }

  /* Bouton « Icône seule » de la charte */
  .carre {
    width: 44px;
    height: 44px;
    flex: none;
    border-radius: 14px;
    border: 2px solid var(--ligne);
    background: transparent;
    color: var(--givre);
    display: flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
    transition: border-color var(--transition);
  }

  .carre:hover {
    border-color: var(--ligne-forte);
  }
</style>
