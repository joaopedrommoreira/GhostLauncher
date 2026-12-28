import { useState } from "react";
import type { Action } from "./useController";

const ACTIONS = ["Maiúsculas", "Apagar", "Mostrar", "Pronto"];
export const CHARACTERS = [
  [..."1234567890"],
  [..."qwertyuiop"],
  [..."asdfghjkl"],
  [..."zxcvbnm"],
  [..."!@#$%&*-_."],
  [..."?+=/():;,~"],
];
const ROWS = [...CHARACTERS, ACTIONS];

/** Teclado na tela para digitar uma senha com o controle. */
export function useKeyboard(onDone: (text: string) => void, onCancel: () => void) {
  const [text, setText] = useState("");
  const [at, setAt] = useState({ row: 1, column: 0 });
  const [upper, setUpper] = useState(false);
  const [visible, setVisible] = useState(false);

  const column = Math.min(at.column, ROWS[at.row].length - 1);
  const shown = (key: string) => (upper && key.length === 1 ? key.toUpperCase() : key);
  const erase = () => setText((value) => value.slice(0, -1));

  function press(key: string) {
    if (key === "Maiúsculas") setUpper(!upper);
    else if (key === "Apagar") erase();
    else if (key === "Mostrar") setVisible(!visible);
    else if (key === "Pronto") onDone(text);
    else setText(text + shown(key));
  }

  function handle(action: Action) {
    const wrap = (value: number, size: number) => (value + size) % size;
    if (action === "up" || action === "down") {
      setAt({ row: wrap(at.row + (action === "up" ? -1 : 1), ROWS.length), column });
    }
    if (action === "left" || action === "right") {
      setAt({ row: at.row, column: wrap(column + (action === "left" ? -1 : 1), ROWS[at.row].length) });
    }
    if (action === "confirm") press(ROWS[at.row][column]);
    if (action === "remove") erase();
    if (action === "favorite") setVisible(!visible);
    if (action === "menu") onDone(text);
    if (action === "back") onCancel();
  }

  const view = (
    <div className="keyboard">
      <output aria-label="Senha digitada">{visible ? text : "•".repeat(text.length)}</output>
      {ROWS.map((row, r) => (
        <div key={r}>
          {row.map((key, c) => (
            <button
              key={key}
              className={r === at.row && c === column ? "focused" : ""}
              aria-pressed={key === "Maiúsculas" ? upper : key === "Mostrar" ? visible : undefined}
              onClick={() => {
                setAt({ row: r, column: c });
                press(key);
              }}
            >
              {shown(key)}
            </button>
          ))}
        </div>
      ))}
    </div>
  );

  return {
    /** Onde está o destaque; muda quando ele anda (para os sons). */
    spot: [at.row, column, text.length, upper, visible].join("|"),
    handle,
    view,
    clear: () => {
      setText("");
      setUpper(false);
      setVisible(false);
      setAt({ row: 1, column: 0 });
    },
  };
}
