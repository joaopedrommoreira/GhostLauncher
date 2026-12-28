import type { Action } from "./useController";

/**
 * Os sons do launcher, gerados na hora (sem arquivos): toques de plástico, como
 * caixinhas na estante, com notas da mesma escala para combinarem entre si.
 */
export type Sound = "move" | "tab" | "select" | "back" | "favorite" | "unfavorite" | "launch" | "error";

const VOLUME = 0.9;
/** Uma mudança na tela só tem som se veio de um botão apertado há pouco. */
const CUE_MS = 1000;
/** Sem tocar nada, solta a saída de áudio: aberta, ela pode impedir o PC de dormir. */
const IDLE_MS = 3000;
/** Som que esperou demais para sair não serve mais. */
const LATE_MS = 250;

let enabled = true;
let context: AudioContext | undefined;
let output: AudioNode;
let noise: AudioBuffer;
let idle: ReturnType<typeof setTimeout> | undefined;
let cue: { action: Action; at: number } | null = null;

function open() {
  if (context) return context;
  context = new AudioContext({ latencyHint: "interactive" });
  const master = context.createGain();
  master.gain.value = VOLUME;
  master.connect(context.destination);
  output = master;
  noise = context.createBuffer(1, context.sampleRate / 5, context.sampleRate);
  const samples = noise.getChannelData(0);
  for (let i = 0; i < samples.length; i++) samples[i] = Math.random() * 2 - 1;
  return context;
}

/** Volume que sobe rápido e some, sem estalos. */
function envelope(ctx: AudioContext, start: number, length: number, volume: number) {
  const gain = ctx.createGain();
  gain.gain.setValueAtTime(0.0001, start);
  gain.gain.exponentialRampToValueAtTime(volume, start + 0.005);
  gain.gain.exponentialRampToValueAtTime(0.0001, start + length);
  gain.connect(output);
  return gain;
}

function note(ctx: AudioContext, frequency: number, delay: number, length: number, volume: number) {
  const start = ctx.currentTime + delay;
  const oscillator = ctx.createOscillator();
  oscillator.type = "triangle";
  oscillator.frequency.value = frequency;
  oscillator.connect(envelope(ctx, start, length, volume));
  oscillator.start(start);
  oscillator.stop(start + length);
}

/** O toque de plástico: um sopro curto de ruído filtrado. */
function tap(ctx: AudioContext, frequency: number, delay: number, length: number, volume: number) {
  const start = ctx.currentTime + delay;
  const source = ctx.createBufferSource();
  source.buffer = noise;
  const filter = ctx.createBiquadFilter();
  filter.type = "bandpass";
  filter.frequency.value = frequency;
  source.connect(filter).connect(envelope(ctx, start, length, volume));
  source.start(start);
  source.stop(start + length);
}

const RECIPES: Record<Sound, (ctx: AudioContext) => void> = {
  move: (ctx) => {
    tap(ctx, 2400, 0, 0.03, 0.25);
    note(ctx, 587, 0, 0.05, 0.12);
  },
  tab: (ctx) => {
    tap(ctx, 1200, 0, 0.12, 0.3);
    note(ctx, 440, 0.02, 0.1, 0.16);
  },
  select: (ctx) => {
    tap(ctx, 1800, 0, 0.03, 0.25);
    note(ctx, 587, 0, 0.09, 0.2);
    note(ctx, 880, 0.05, 0.14, 0.2);
  },
  back: (ctx) => {
    tap(ctx, 1000, 0, 0.03, 0.25);
    note(ctx, 587, 0, 0.08, 0.18);
    note(ctx, 440, 0.05, 0.12, 0.18);
  },
  favorite: (ctx) => {
    note(ctx, 880, 0, 0.12, 0.16);
    note(ctx, 1175, 0.07, 0.12, 0.16);
    note(ctx, 1760, 0.14, 0.3, 0.14);
  },
  unfavorite: (ctx) => {
    note(ctx, 880, 0, 0.1, 0.16);
    note(ctx, 587, 0.07, 0.18, 0.16);
  },
  // A caixa abre e o acorde cresce: o único som longo, porque é o momento do jogo.
  launch: (ctx) => {
    tap(ctx, 900, 0, 0.18, 0.4);
    note(ctx, 147, 0, 1.2, 0.3);
    [294, 440, 587, 740, 1175].forEach((frequency, i) => note(ctx, frequency, 0.06 + i * 0.08, 1.1, 0.15));
  },
  error: (ctx) => {
    note(ctx, 220, 0, 0.14, 0.25);
    note(ctx, 208, 0.12, 0.22, 0.25);
  },
};

export function play(sound: Sound) {
  // Um aperto, um som: este vale no lugar do som comum da mudança de tela.
  cue = null;
  if (!enabled) return;
  try {
    const ctx = open();
    const asked = performance.now();
    void ctx
      .resume()
      .then(() => {
        if (performance.now() - asked > LATE_MS) return;
        RECIPES[sound](ctx);
        clearTimeout(idle);
        idle = setTimeout(() => void ctx.suspend().catch(() => {}), IDLE_MS);
      })
      .catch(() => {});
  } catch {
    // Sem saída de áudio: o launcher segue mudo.
  }
}

export function setSoundEnabled(value: boolean) {
  enabled = value;
}

/** Guarda o botão apertado; o som sai se ele mudar alguma coisa na tela. */
export function expectChange(action: Action) {
  cue = { action, at: performance.now() };
}

/** Chamado quando o destaque ou a tela muda. `closed` = uma tela se fechou. */
export function screenChanged(closed: boolean) {
  if (!cue || performance.now() - cue.at > CUE_MS) return;
  switch (cue.action) {
    case "back":
      return play("back");
    case "menu":
      return play(closed ? "back" : "select");
    case "confirm":
    case "remove":
      return play("select");
    case "prevShelf":
    case "nextShelf":
    case "prevLetter":
    case "nextLetter":
      return play("tab");
    default:
      return play("move");
  }
}
