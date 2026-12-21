<!-- Bascule entre les deux outils : Convertir (bleu Cobalt) / Compresser (orange Braise). -->
<script lang="ts">
  import { ArrowLeftRight, Shrink } from "@lucide/svelte";
  import Segmented from "./Segmented.svelte";
  import type { Mode } from "./fichiers";
  import { t } from "./i18n.svelte";

  interface Props {
    mode: Mode;
    onmode: (mode: Mode) => void;
    desactive?: boolean;
  }
  let { mode, onmode, desactive = false }: Props = $props();

  const options = $derived([
    { id: "convertir" as const, libelle: t("Conversion"), icone: ArrowLeftRight },
    { id: "compresser" as const, libelle: t("Compression"), icone: Shrink },
  ]);
</script>

<span
  class="bascule"
  style:--segment-actif={`var(--mode-${mode})`}
  style:--segment-actif-texte={`var(--mode-${mode}-texte)`}
>
  <Segmented {options} valeur={mode} onchange={onmode} etiquette={t("Outil")} {desactive} />
</span>

<style>
  .bascule {
    display: contents;
  }
</style>
