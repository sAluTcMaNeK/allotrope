<!--
  Réglages de compression, au choix :
  - par taux : un curseur, « réduire le poids de 40 % » ;
  - par taille cible : trois niveaux prêts à l'emploi, ou un curseur de taille maximale.
  Plus les dimensions maximales des images et la définition maximale des vidéos (selon la famille).
  Utilisé au-dessus de la file d'attente, dans « Compresser un PDF » et dans les Paramètres.
-->
<script lang="ts">
  import { ChevronDown } from "@lucide/svelte";
  import Segmented from "./Segmented.svelte";
  import {
    HAUTEURS_MAX,
    NIVEAUX,
    PALIERS_TAILLE,
    TAILLES_MAX,
    formaterTaille,
    palierProche,
    type Famille,
    type OptionsCompression,
  } from "./fichiers";
  import { pourcent, t } from "./i18n.svelte";

  interface Props {
    options: OptionsCompression;
    onchange: (modification: Partial<OptionsCompression>) => void;
    desactive?: boolean;
    /** Préfixe des identifiants HTML (deux instances peuvent coexister). */
    id: string;
    /** Famille affichée, ou `null` (accueil, paramètres) pour proposer tous les réglages. */
    famille?: Famille | null;
  }
  let { options, onchange, desactive = false, id, famille = null }: Props = $props();

  const pourImages = $derived(famille === null || famille === "image");
  const pourVideos = $derived(famille === null || famille === "video");

  const types = $derived([
    { id: "taux" as const, libelle: t("Par taux") },
    { id: "taille" as const, libelle: t("Par taille cible") },
  ]);

  const palier = $derived(palierProche(options.tailleCible));
</script>

<div class="champs">
  <Segmented
    options={types}
    valeur={options.type}
    onchange={(type) => onchange({ type })}
    etiquette={t("Mode de compression")}
    {desactive}
  />

  {#if options.type === "taux"}
    <div class="champ large">
      <div class="ligne">
        <label class="etiquette" for="{id}-taux">{t("Taux de compression")}</label>
        <span class="valeur">−{pourcent(options.taux)}</span>
      </div>
      <input
        id="{id}-taux"
        type="range"
        min="5"
        max="95"
        step="5"
        value={options.taux}
        disabled={desactive}
        oninput={(e) => onchange({ taux: Number(e.currentTarget.value) })}
      />
      <div class="ligne legende">
        <span>{t("Meilleure qualité")}</span>
        <span>{t("Fichier plus léger")}</span>
      </div>
    </div>
  {:else}
    <div class="champ entier">
      <div class="niveaux" role="group" aria-label={t("Niveau de compression")}>
        {#each NIVEAUX as niveau (niveau.id)}
          <button
            class="niveau"
            class:actif={options.niveau === niveau.id}
            aria-pressed={options.niveau === niveau.id}
            disabled={desactive}
            onclick={() => onchange({ niveau: niveau.id })}
          >
            {niveau.libelle}
            <span class="gain">−{pourcent(niveau.taux)}</span>
          </button>
        {/each}
      </div>
    </div>
    <div class="champ large" class:inutilise={options.niveau !== null}>
      <div class="ligne">
        <label class="etiquette" for="{id}-cible">{t("Ou une taille maximale par fichier")}</label>
        <span class="valeur">{formaterTaille(options.tailleCible)}</span>
      </div>
      <!-- Déplacer (ou cliquer) le curseur remplace le niveau choisi -->
      <input
        id="{id}-cible"
        type="range"
        min="0"
        max={PALIERS_TAILLE.length - 1}
        step="1"
        value={palier}
        aria-valuetext={formaterTaille(options.tailleCible)}
        disabled={desactive}
        oninput={(e) => onchange({ tailleCible: PALIERS_TAILLE[Number(e.currentTarget.value)], niveau: null })}
        onclick={() => options.niveau !== null && onchange({ niveau: null })}
      />
      <div class="ligne legende">
        <span>{formaterTaille(PALIERS_TAILLE[0])}</span>
        <span>{formaterTaille(PALIERS_TAILLE[PALIERS_TAILLE.length - 1])}</span>
      </div>
    </div>
  {/if}

  {#if pourImages}
    <div class="champ">
      <label class="etiquette" for="{id}-dimensions">
        {famille ? t("Dimensions maximales") : t("Images : dimensions max.")}
      </label>
      <span class="selecteur">
        <select
          id="{id}-dimensions"
          value={String(options.tailleMax)}
          disabled={desactive}
          onchange={(e) => {
            const v = e.currentTarget.value;
            onchange({ tailleMax: v === "null" ? null : Number(v) });
          }}
        >
          {#each TAILLES_MAX as taille (taille.valeur)}
            <option value={String(taille.valeur)}>{taille.libelle}</option>
          {/each}
        </select>
        <span class="chevron"><ChevronDown size={14} strokeWidth={3} /></span>
      </span>
    </div>
  {/if}

  {#if pourVideos}
    <div class="champ">
      <label class="etiquette" for="{id}-definition">
        {famille ? t("Définition maximale") : t("Vidéos : définition max.")}
      </label>
      <span class="selecteur">
        <select
          id="{id}-definition"
          value={String(options.hauteurMax)}
          disabled={desactive}
          onchange={(e) => {
            const v = e.currentTarget.value;
            onchange({ hauteurMax: v === "null" ? null : Number(v) });
          }}
        >
          {#each HAUTEURS_MAX as hauteur (hauteur.valeur)}
            <option value={String(hauteur.valeur)}>{hauteur.libelle}</option>
          {/each}
        </select>
        <span class="chevron"><ChevronDown size={14} strokeWidth={3} /></span>
      </span>
    </div>
  {/if}
</div>

<style>
  .champs {
    --segment-actif: var(--mode-compresser);
    --segment-actif-texte: var(--mode-compresser-texte);
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: 20px 28px;
  }

  .champ {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .champ.large {
    flex: 1 1 260px;
  }

  .champ.entier {
    flex: 1 1 100%;
  }

  .ligne {
    display: flex;
    justify-content: space-between;
    gap: 12px;
  }

  .etiquette {
    font-size: 14px;
    font-weight: 800;
  }

  .valeur {
    font-size: 14px;
    font-weight: 900;
    color: var(--mode-compresser);
  }

  .legende {
    font-size: 12px;
    font-weight: 700;
    color: var(--texte-secondaire);
  }

  /* Un niveau est choisi : le curseur de taille ne sert pas, mais reste utilisable */
  .inutilise .etiquette,
  .inutilise .valeur {
    color: var(--texte-secondaire);
  }

  .inutilise input[type="range"] {
    opacity: 0.55;
  }

  .niveaux {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(170px, 1fr));
    gap: 12px;
  }

  .niveau {
    min-height: 56px;
    padding: 8px 16px;
    border-radius: 16px;
    border: 2px solid var(--ligne-forte);
    background: var(--abysse);
    color: var(--givre);
    font-family: inherit;
    font-size: 14px;
    font-weight: 800;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    cursor: pointer;
    transition:
      background var(--transition),
      border-color var(--transition);
  }

  .niveau .gain {
    font-size: 13px;
    font-weight: 700;
    color: var(--texte-secondaire);
  }

  .niveau:hover:not(:disabled) {
    border-color: var(--givre);
  }

  .niveau.actif {
    background: var(--mode-compresser);
    border-color: var(--givre);
    color: var(--mode-compresser-texte);
  }

  .niveau.actif .gain {
    color: var(--mode-compresser-texte);
  }

  .niveau:disabled {
    opacity: 0.6;
    cursor: default;
  }

  input[type="range"] {
    width: 100%;
    accent-color: var(--mode-compresser);
  }

  select {
    height: 44px;
    border-radius: 14px;
    border: 2px solid var(--ligne-forte);
    background: var(--abysse);
    color: var(--givre);
    font-family: inherit;
    font-size: 14px;
    font-weight: 800;
    appearance: none;
    padding: 0 36px 0 16px;
    cursor: pointer;
  }

  .selecteur {
    position: relative;
    display: flex;
    align-items: center;
  }

  select:disabled {
    opacity: 0.6;
    cursor: default;
  }

  option {
    background: var(--surface);
  }

  .chevron {
    position: absolute;
    right: 14px;
    display: flex;
    pointer-events: none;
  }
</style>
