import { useEffect, useRef } from "react";

export type Action =
  | "left"
  | "right"
  | "up"
  | "down"
  | "confirm"
  | "back"
  | "favorite"
  | "remove"
  | "prevShelf"
  | "nextShelf"
  | "prevLetter"
  | "nextLetter"
  | "menu";

// Índices do mapeamento "standard" da Gamepad API (layout Xbox).
const BUTTONS: Record<number, Action> = {
  0: "confirm",
  1: "back",
  2: "remove",
  3: "favorite",
  4: "prevShelf",
  5: "nextShelf",
  6: "prevLetter",
  7: "nextLetter",
  9: "menu",
  12: "up",
  13: "down",
  14: "left",
  15: "right",
};

const KEYS: Record<string, Action> = {
  ArrowLeft: "left",
  ArrowRight: "right",
  ArrowUp: "up",
  ArrowDown: "down",
  Enter: "confirm",
  Backspace: "back",
  f: "favorite",
  F: "favorite",
  Delete: "remove",
  q: "prevShelf",
  Q: "prevShelf",
  e: "nextShelf",
  E: "nextShelf",
  Escape: "menu",
  PageUp: "prevLetter",
  PageDown: "nextLetter",
};

const REPEATS: Action[] = ["left", "right", "up", "down", "prevLetter", "nextLetter"];
const FIRST_REPEAT_MS = 400;
const NEXT_REPEAT_MS = 120;
const STICK_THRESHOLD = 0.5;

function pressedActions(): Set<Action> {
  const pressed = new Set<Action>();
  for (const pad of navigator.getGamepads()) {
    if (!pad) continue;
    pad.buttons.forEach((button, i) => {
      if (button.pressed && BUTTONS[i]) pressed.add(BUTTONS[i]);
    });
    const [x = 0, y = 0] = pad.axes;
    if (x < -STICK_THRESHOLD) pressed.add("left");
    if (x > STICK_THRESHOLD) pressed.add("right");
    if (y < -STICK_THRESHOLD) pressed.add("up");
    if (y > STICK_THRESHOLD) pressed.add("down");
  }
  return pressed;
}

/** Traduz controle e teclado nas mesmas ações. */
export function useController(onAction: (action: Action) => void) {
  const handler = useRef(onAction);
  handler.current = onAction;

  useEffect(() => {
    // Para cada botão segurado, o momento da próxima repetição.
    const held = new Map<Action, number>();
    let frame = 0;

    const poll = (now: number) => {
      const pressed = pressedActions();
      // Sem foco (um jogo está na frente), o launcher não reage ao controle.
      const focused = document.hasFocus();

      for (const action of held.keys()) {
        if (!pressed.has(action)) held.delete(action);
      }
      for (const action of pressed) {
        const next = held.get(action);
        if (!focused) {
          held.set(action, Infinity);
        } else if (next === undefined) {
          held.set(action, REPEATS.includes(action) ? now + FIRST_REPEAT_MS : Infinity);
          handler.current(action);
        } else if (now >= next) {
          held.set(action, now + NEXT_REPEAT_MS);
          handler.current(action);
        }
      }
      frame = requestAnimationFrame(poll);
    };

    const onKey = (event: KeyboardEvent) => {
      const action = KEYS[event.key];
      if (!action) return;
      event.preventDefault();
      if (event.repeat && !REPEATS.includes(action)) return;
      handler.current(action);
    };

    frame = requestAnimationFrame(poll);
    window.addEventListener("keydown", onKey);
    return () => {
      cancelAnimationFrame(frame);
      window.removeEventListener("keydown", onKey);
    };
  }, []);
}
