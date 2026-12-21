<!--
  Réglages de l'opération, à choisir avant (ou après) avoir ajouté des fichiers :
  format de sortie sur la page d'un type de fichiers, réglages de compression.
-->
<script lang="ts">
  import { Info } from "@lucide/svelte";
  import CompressionFields from "./CompressionFields.svelte";
  import Segmented from "./Segmented.svelte";
  import { FAMILLES, type Famille, type Mode, type OptionsCompression } from "./fichiers";
  import { t } from "./i18n.svelte";

  interface Props {
    mode: Mode;
    /** Famille de la page, ou `null` sur l'accueil. */
    famille: Famille | null;
    /** Format de sortie choisi pour la famille (onglet Conversion). */
    cible: string;
    compression: OptionsCompression;
    desactive: boolean;
    oncible: (cible: string) => void;
    oncompression: (modification: Partial<OptionsCompression>) => void;
  }
  let { mode, famille, cible, compression, desactive, oncible, oncompression }: Props = $props();

  const infos = $derived(famille ? FAMILLES[famille] : null);
  /** Message si l'outil n'est pas encore disponible pour cette famille. */
  const indisponible = $derived(infos ? (mode === "convertir" ? infos.conversion : infos.compression) : null);
</script>

{#if mode === "convertir" && !infos}
  <p class="astuce">
    <Info size={16} strokeWidth={2.6} />
    {t("Le format de sortie se choisit pour chaque fichier. Pour convertir tout un lot dans le même format, choisissez d'abord un type de fichiers dans le menu.")}
  </p>
{:else}
  <section class="panneau" aria-label={t("Réglages")}>
    {#if mode === "convertir" && infos}
      <div class="champ">
        <div class="etiquette">{t("Convertir en")}</div>
        <span class="bascule">
          <Segmented
            options={infos.cibles}
            valeur={cible}
            onchange={oncible}
            etiquette={t("Format de sortie")}
            desactive={desactive || indisponible !== null}
          />
        </span>
      </div>
      {#if famille === "image" && cible === "svg"}
        <p class="note">
          <Info size={16} strokeWidth={2.6} />
          {t("La vectorisation trace les contours de chaque zone de couleur : idéale pour les logos, icônes et dessins en aplats. Une photo devient une image aux couleurs simplifiées, façon affiche.")}
        </p>
      {/if}
    {:else if !indisponible}
      <CompressionFields id="file" options={compression} onchange={oncompression} {desactive} {famille} />
      {#if famille === "audio"}
        <p class="note">
          <Info size={16} strokeWidth={2.6} />
          {t("Les fichiers sans perte (WAV, FLAC…) ne se compressent pas : convertissez-les en MP3, M4A ou OPUS.")}
        </p>
      {/if}
    {/if}

    {#if indisponible}
      <p class="note">
        <Info size={16} strokeWidth={2.6} />
        {indisponible}
      </p>
    {/if}
  </section>
{/if}

<style>
  .panneau {
    display: flex;
    flex-direction: column;
    gap: 16px;
    padding: 18px 20px;
    border-radius: 22px;
    border: 2px solid var(--ligne);
    background: var(--surface);
  }

  .champ {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 10px;
  }

  .etiquette {
    font-size: 14px;
    font-weight: 800;
  }

  .bascule {
    --segment-actif: var(--mode-convertir);
    --segment-actif-texte: var(--mode-convertir-texte);
  }

  .astuce,
  .note {
    margin: 0;
    display: flex;
    align-items: flex-start;
    gap: 10px;
    font-size: 13px;
    font-weight: 600;
    color: var(--texte-secondaire);
    line-height: 1.4;
  }

  .astuce :global(svg),
  .note :global(svg) {
    flex: none;
    margin-top: 1px;
  }
</style>
