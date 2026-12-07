<script lang="ts">
  import { tick } from "svelte";
  import { t } from "../i18n/index.svelte";
  import { projectStore, type StudioMode } from "../stores/project.svelte";
  import { ui } from "../ui/state.svelte";
  import { markGuideSeen } from "./firstRun";
  import MIcon from "./MIcon.svelte";
  import type { GlyphName } from "./glyphs";
  import Window from "./Window.svelte";

  /**
   * The help guide of the modern interface. It opens by itself the first
   * time Kinodisc 1.3.7 starts (see `firstRun.ts`), and again with F1 or the
   * help button. One step per stage of the top bar, in the order a disc is
   * made; each step can take the person to that stage.
   */
  interface Props {
    onClose: () => void;
  }

  let { onClose }: Props = $props();

  interface Step {
    glyph: GlyphName;
    title: string;
    body: string;
    tips: string[];
    stage?: StudioMode;
    action?: string;
  }

  const steps: Step[] = [
    {
      glyph: "disc",
      title: "Bienvenido a Kinodisc",
      body: "Kinodisc convierte tus vídeos en un DVD, un AVCHD o un Blu-ray con menús, como los discos de películas. Esta guía te muestra en un minuto dónde está cada cosa.",
      tips: [
        "Arriba están las etapas del disco, de izquierda a derecha: Vídeos, Menú, Audio y subtítulos, Espacio y calidad, Vista previa y Producir disco.",
        "Tus vídeos originales nunca se modifican: todo se guarda en un archivo de proyecto.",
        "Vuelve a abrir esta guía cuando quieras con F1 o con el botón «?» de la barra de arriba.",
      ],
    },
    {
      glyph: "file",
      title: "Crea un proyecto",
      body: "«Nuevo proyecto» solo te pide el tipo de disco y su formato. DVD-Video funciona en casi cualquier reproductor; AVCHD y Blu-ray dan alta definición y necesitan un reproductor Blu-ray o una consola.",
      tips: [
        "En un DVD eliges NTSC o PAL según tu país; Kinodisc nunca lo cambia por su cuenta.",
        "La capacidad, la pantalla 16:9 o 4:3, la región y la etiqueta están en «Ajustes del disco», el botón de la derecha de la barra.",
      ],
      action: "Nuevo proyecto",
    },
    {
      glyph: "film",
      title: "Vídeos: añade y recorta",
      body: "Importa tus vídeos o arrástralos a la ventana: cada uno es un episodio del disco. En la línea de tiempo marcas el inicio y el fin y pones capítulos.",
      tips: [
        "Las flechas avanzan un fotograma, un segundo o un minuto, según el paso que elijas; el control «Zoom» acerca la línea de tiempo hasta ver cada fotograma.",
        "En la línea de tiempo también ves la onda del sonido y los capítulos.",
        "«Imagen…» gira, recorta bordes negros y corrige brillo, color, ruido y entrelazado.",
      ],
      stage: "trim",
      action: "Ir a Vídeos",
    },
    {
      glyph: "grid",
      title: "Menú: el que verás en la tele",
      body: "Pulsa «Plantillas…» y elige un diseño: Kinodisc crea un botón por episodio. Después cambias cada cosa en las pestañas Botón, Fondo, Sonido y Animación.",
      tips: [
        "Las miniaturas de los episodios pueden moverse: pulsa «Animar todas las miniaturas» en la pestaña Animación.",
        "Clic derecho sobre un botón para duplicarlo; el mismo menú alinea o reparte todos los botones del menú.",
      ],
      stage: "menu",
      action: "Ir a Menú",
    },
    {
      glyph: "subs",
      title: "Audio y subtítulos",
      body: "Una fila por pista: idioma, formato y desfase. Añade otro idioma de audio o subtítulos en .srt, .ass o .vtt.",
      tips: ["Si mezclas episodios estéreo y 5.1 en una misma pista, el disco la deja en estéreo para que todos suenen igual."],
      stage: "tracks",
      action: "Ir a Audio y subtítulos",
    },
    {
      glyph: "gauge",
      title: "Espacio y calidad",
      body: "La barra de abajo muestra cuánto del disco ocupas. Kinodisc reparte el espacio entre los episodios según lo difícil de cada uno y llena el disco hasta casi el 100 %.",
      tips: [
        "Dale más prioridad a un episodio para que reciba más calidad que los demás.",
        "Si el contenido no cabe, la barra se pone roja y te lo dice.",
      ],
      stage: "vbr",
      action: "Ir a Espacio y calidad",
    },
    {
      glyph: "eye",
      title: "Vista previa con el mando",
      body: "Prueba el disco como en el reproductor: muévete con las flechas del teclado y Enter, o con el mando dibujado a la derecha.",
      tips: ["Si a un botón no se llega con las flechas, lo verás en «Avisos», debajo del mando."],
      stage: "simulator",
      action: "Ir a Vista previa",
    },
    {
      glyph: "flame",
      title: "Producir disco",
      body: "Elige si haces una imagen ISO, una carpeta o grabas el disco directamente. Al terminar, Kinodisc revisa el disco que hizo.",
      tips: [
        "Si tienes grabadora, pon el disco vacío antes de empezar: Kinodisc lee su tamaño real y lo llena por completo.",
        "En AVCHD y Blu-ray, «Compresión: Máxima» da más calidad en el mismo espacio y tarda más.",
        "Para trabajos largos puedes pedir que la computadora se apague al terminar.",
      ],
      action: "Producir disco",
    },
  ];

  let index = $state(0);
  const step = $derived(steps[index]);
  const last = $derived(index === steps.length - 1);
  const project = $derived(projectStore.project);

  let nextButton = $state<HTMLButtonElement>();
  let startButton = $state<HTMLButtonElement>();

  /** «Siguiente» becomes «Empezar» on the last step: the focus follows it
   *  instead of falling to the page (F-618). */
  function next() {
    const focused = document.activeElement === nextButton;
    index += 1;
    if (focused && index === steps.length - 1) void tick().then(() => startButton?.focus());
  }

  /** Back to step 1 disables «Atrás»: the focus moves to «Siguiente». */
  function back() {
    index -= 1;
    if (index === 0) void tick().then(() => nextButton?.focus());
  }

  function close() {
    markGuideSeen();
    onClose();
  }

  /** Whether the step's button can do something now. */
  function canAct(item: Step): boolean {
    if (item.action === "Nuevo proyecto") return true;
    if (item.action === "Producir disco") return (project?.episodes.length ?? 0) > 0;
    return Boolean(project);
  }

  function act(item: Step) {
    if (item.action === "Nuevo proyecto") {
      close();
      ui.open("newProject");
      return;
    }
    if (item.action === "Producir disco") {
      close();
      projectStore.productionOpen = true;
      return;
    }
    if (item.stage && project) {
      projectStore.studioMode = item.stage;
      close();
    }
  }

  function onKey(event: KeyboardEvent) {
    // A key sent to the page itself has no element target (F-1027).
    const target = event.target instanceof Element ? event.target : null;
    if (target?.closest("input, select, textarea")) return;
    if (event.key === "ArrowRight" && !last) {
      event.preventDefault();
      index += 1;
    } else if (event.key === "ArrowLeft" && index > 0) {
      event.preventDefault();
      index -= 1;
    }
  }
</script>

<svelte:window onkeydown={onKey} />

<Window title={t("Guía de Kinodisc")} sub={t("Paso {current} de {total}", { current: index + 1, total: steps.length })} width={760} onclose={close}>
  <div class="guide">
    <nav class="steps" aria-label={t("Pasos de la guía")}>
      {#each steps as item, n (item.title)}
        <button type="button" aria-current={n === index ? "step" : undefined} onclick={() => (index = n)}>
          <span class="num">{n + 1}</span>
          <span class="name">{t(item.title)}</span>
        </button>
      {/each}
    </nav>
    <section class="body" aria-live="polite">
      <div class="art" aria-hidden="true"><MIcon name={step.glyph} size={34} /></div>
      <h3>{t(step.title)}</h3>
      <p>{t(step.body)}</p>
      <ul>
        {#each step.tips as tip (tip)}
          <li>{t(tip)}</li>
        {/each}
      </ul>
      {#if step.action}
        <button type="button" class="m-btn" disabled={!canAct(step)} onclick={() => act(step)}>
          {t(step.action)}
        </button>
        {#if !canAct(step)}
          <p class="m-hint">
            {project ? t("Añade al menos un vídeo para producir el disco") : t("Crea o abre un proyecto para ir a esta etapa.")}
          </p>
        {/if}
      {/if}
    </section>
  </div>

  {#snippet footer()}
    <button type="button" class="m-btn m-btn-flat" onclick={close}>{t("Saltar la guía")}</button>
    <span class="m-grow"></span>
    <!-- No dead «Atrás» on the first step (a disabled button that takes the
         focus loses it to the page, F-617). -->
    {#if index > 0}
      <button type="button" class="m-btn" onclick={back}>{t("Atrás")}</button>
    {/if}
    {#if last}
      <button type="button" class="m-btn m-btn-go" bind:this={startButton} onclick={close}>{t("Empezar")}</button>
    {:else}
      <button type="button" class="m-btn m-btn-go" bind:this={nextButton} onclick={next}>{t("Siguiente")}</button>
    {/if}
  {/snippet}
</Window>

<style>
  .guide {
    display: grid;
    grid-template-columns: 220px minmax(0, 1fr);
    /* The same height on every step, so the window does not jump. */
    height: 400px;
  }
  .steps {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 10px 8px;
    border-right: 1px solid var(--m-line-soft);
    background: var(--m-well);
  }
  .steps button {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 8px;
    border-radius: 4px;
    color: var(--m-muted);
    text-align: left;
  }
  .steps button:hover {
    color: var(--m-text);
  }
  .steps button[aria-current="step"] {
    background: var(--m-blue-soft);
    color: var(--m-on-soft);
    font-weight: 600;
  }
  .num {
    display: inline-flex;
    width: 20px;
    height: 20px;
    flex: none;
    align-items: center;
    justify-content: center;
    border: 1px solid var(--m-line);
    border-radius: 50%;
    font-size: 11px;
    font-variant-numeric: tabular-nums;
  }
  .name {
    min-width: 0;
  }
  .body {
    display: flex;
    min-width: 0;
    flex-direction: column;
    align-items: flex-start;
    gap: 10px;
    overflow-y: auto;
    padding: 18px 22px;
  }
  .art {
    display: flex;
    width: 56px;
    height: 56px;
    align-items: center;
    justify-content: center;
    border-radius: 10px;
    background: var(--m-blue-soft);
    color: var(--m-blue-text);
  }
  h3 {
    margin: 0;
    font-size: 17px;
    font-weight: 650;
  }
  p {
    margin: 0;
    line-height: 1.5;
  }
  ul {
    display: flex;
    margin: 0;
    padding-left: 18px;
    flex-direction: column;
    gap: 6px;
    color: var(--m-muted);
    line-height: 1.45;
  }
  @media (max-width: 760px) {
    .guide {
      height: auto;
      grid-template-columns: minmax(0, 1fr);
    }
    .steps {
      display: none;
    }
  }
</style>
