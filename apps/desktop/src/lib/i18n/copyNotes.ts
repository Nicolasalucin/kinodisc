/**
 * Why an episode of a Blu-ray or AVCHD disc is copied or encoded again, in
 * the words of the interface. Shared by the classic properties column and
 * the modern episode column.
 */
import { i18n, t } from "./index.svelte";

// Stream-copy notes come from Rust in Spanish with values; other locales
// use the per-code explanation.
const COPY_NOTES: Record<string, string> = {
  COPY_OK: "Compatible: el vídeo se copia sin recodificar (más rápido y sin pérdida).",
  COPY_DISABLED: "Recodificación elegida para este episodio.",
  COPY_FILTERS: "Tiene ajustes de imagen (girar, recortar, color…); se recodifica.",
  COPY_BURNED_SUBTITLES: "Los subtítulos se dibujan en la imagen; se recodifica.",
  COPY_NO_VIDEO: "El archivo no tiene vídeo analizable.",
  COPY_CODEC: "El vídeo no es H.264; se recodifica.",
  COPY_PROFILE: "El perfil H.264 no es High o Main; se recodifica.",
  COPY_LEVEL: "El nivel H.264 supera el máximo del disco; se recodifica.",
  COPY_PIXEL_FORMAT: "El formato de color no es yuv420p (8 bits); se recodifica.",
  COPY_COLOUR: "La codificación de color del vídeo no es la del disco; se recodifica para convertirla.",
  COPY_RESOLUTION: "La resolución del vídeo no coincide con la del proyecto; se recodifica.",
  COPY_FRAME_RATE: "Los fps del vídeo no coinciden con los del proyecto; se recodifica.",
  COPY_SCAN: "El barrido (progresivo/entrelazado) no coincide con el proyecto; se recodifica.",
  COPY_TRIM: "El episodio está recortado al principio; para copiar sin recodificar no puede haber recorte inicial.",
  COPY_BITRATE: "El bitrate del vídeo es desconocido o supera el máximo del disco; se recodifica.",
};

export function copyNote(code: string | null | undefined, note: string): string {
  if (i18n.locale === "es" || !code || !COPY_NOTES[code]) return t(note);
  return t(COPY_NOTES[code]);
}
