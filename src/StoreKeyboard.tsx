import { useEffect, useRef, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { CHARACTERS } from "./Keyboard";
import { play, setSoundEnabled } from "./sound";
import "./StoreKeyboard.css";

const ACTIONS = ["Maiúsculas", "Espaço", "Apagar", "Enter", "Fechar"];
const ROWS = [...CHARACTERS, ACTIONS];
const START = { row: 1, column: 0 };

type Input = "up" | "down" | "left" | "right" | "press" | "erase" | "space" | "shift" | "enter";

/** O teclado por cima das lojas. Não guarda o texto: cada tecla vai direto para a página. */
export function StoreKeyboard() {
  const [at, setAt] = useState(START);
  const [upper, setUpper] = useState(false);
  const [error, setError] = useState("");
  /** Uma tecla de cada vez, na ordem em que foram apertadas. */
  const queue = useRef(Promise.resolve());

  const column = Math.min(at.column, ROWS[at.row].length - 1);
  const shown = (key: string) => (upper && key.length === 1 ? key.toUpperCase() : key);

  function send(command: string, args?: Record<string, string>) {
    if (!isTauri()) return;
    queue.current = queue.current
      .then(() => invoke<void>(command, args))
      .then(() => setError(""))
      .catch((reason) => setError(String(reason)));
  }

  function press(key: string) {
    play("select");
    if (key === "Maiúsculas") setUpper(!upper);
    else if (key === "Espaço") send("store_type", { text: " " });
    else if (key === "Apagar") send("store_press", { key: "Backspace" });
    else if (key === "Enter") {
      send("store_press", { key: "Enter" });
      send("store_keyboard_close");
    } else if (key === "Fechar") send("store_keyboard_close");
    else send("store_type", { text: shown(key) });
  }

  function handle(input: Input) {
    const wrap = (value: number, size: number) => (value + size) % size;
    if (input === "press") return press(ROWS[at.row][column]);
    if (input === "erase") return press("Apagar");
    if (input === "space") return press("Espaço");
    if (input === "shift") return press("Maiúsculas");
    if (input === "enter") return press("Enter");
    play("move");
    if (input === "up" || input === "down") {
      setAt({ row: wrap(at.row + (input === "up" ? -1 : 1), ROWS.length), column });
    } else {
      setAt({ row: at.row, column: wrap(column + (input === "left" ? -1 : 1), ROWS[at.row].length) });
    }
  }

  const handler = useRef(handle);
  handler.current = handle;

  useEffect(() => {
    if (!isTauri()) return;
    const stops = [
      listen<Input>("keyboard-input", (event) => handler.current(event.payload)),
      listen("keyboard-shown", () => {
        setSoundEnabled(localStorage.getItem("sons") !== "false");
        setAt(START);
        setUpper(false);
        setError("");
      }),
    ];
    return () => stops.forEach((stop) => void stop.then((off) => off()));
  }, []);

  return (
    <div className="store-keyboard" role="group" aria-label="Teclado">
      {ROWS.map((row, r) => (
        <div key={r}>
          {row.map((key, c) => (
            <button
              key={key}
              className={r === at.row && c === column ? "focused" : ""}
              aria-pressed={key === "Maiúsculas" ? upper : undefined}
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
      {error ? (
        <p role="alert">{error}</p>
      ) : (
        <p>
          <kbd>X</kbd> Apagar <kbd>Y</kbd> Espaço <kbd>LB</kbd> Maiúsculas <kbd>Start</kbd> Enter <kbd>RB</kbd> Fechar
        </p>
      )}
    </div>
  );
}
