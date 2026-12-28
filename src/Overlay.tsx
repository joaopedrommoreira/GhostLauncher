import { useEffect, useRef, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import "./Overlay.css";

type Playing = { title: string; seconds: number };
type Action = "up" | "down" | "confirm" | "back";

type Option = { label: string; run: () => void; ask?: string };

const KEYS: Record<string, Action> = {
  ArrowUp: "up",
  ArrowDown: "down",
  Enter: "confirm",
  Backspace: "back",
  Escape: "back",
};

function duration(seconds: number) {
  const minutes = Math.floor(seconds / 60);
  if (minutes < 1) return "menos de 1 min";
  const hours = Math.floor(minutes / 60);
  return hours === 0 ? `${minutes} min` : `${hours} h ${minutes % 60} min`;
}

/** "2026-12-27 23-09-41", para o nome do arquivo. */
function stamp(now = new Date()) {
  const two = (n: number) => String(n).padStart(2, "0");
  return `${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())} ${two(now.getHours())}-${two(now.getMinutes())}-${two(now.getSeconds())}`;
}

export function Overlay() {
  const [playing, setPlaying] = useState<Playing | null>(null);
  const [index, setIndex] = useState(0);
  /** A pergunta antes de fechar o jogo ou o PC; null = menu. */
  const [asking, setAsking] = useState<{ option: Option; yes: boolean } | null>(null);
  const [message, setMessage] = useState("");
  const [now, setNow] = useState(new Date());
  const busy = useRef(false);
  /** A volta depois de um print não pode apagar o aviso dele. */
  const keep = useRef(false);

  const call = (command: string, args?: Record<string, unknown>) => {
    busy.current = true;
    return invoke<string>(command, args)
      .catch((reason) => {
        setMessage(String(reason));
        return undefined;
      })
      .finally(() => (busy.current = false));
  };

  const options: Option[] = [
    { label: "Voltar ao jogo", run: () => void call("overlay_close") },
    {
      label: "Tirar print",
      run: () => {
        keep.current = true;
        setMessage("");
        void call("overlay_screenshot", { stamp: stamp() }).then(
          (path) => path && setMessage("Print salvo em Imagens, na pasta GhostLauncher."),
        );
      },
    },
    { label: "Modo desktop", run: () => void call("desktop_mode") },
    {
      label: "Sair do jogo",
      ask: "Fechar o jogo? O que não estiver salvo será perdido.",
      run: () => {
        setMessage("Fechando o jogo…");
        void call("overlay_quit_game");
      },
    },
    {
      label: "Reiniciar o PC",
      ask: "Reiniciar o PC agora? O que não estiver salvo será perdido.",
      run: () => void call("reboot_pc"),
    },
    {
      label: "Desligar o PC",
      ask: "Desligar o PC agora? O que não estiver salvo será perdido.",
      run: () => void call("shutdown_pc"),
    },
  ];

  function choose(option: Option) {
    // Nas perguntas, o destaque começa em cancelar.
    if (option.ask) setAsking({ option, yes: false });
    else option.run();
  }

  function handle(action: Action) {
    if (busy.current) return;
    if (asking) {
      if (action === "up" || action === "down") setAsking({ ...asking, yes: !asking.yes });
      if (action === "back") setAsking(null);
      if (action === "confirm") {
        setAsking(null);
        if (asking.yes) asking.option.run();
      }
      return;
    }
    if (action === "up") setIndex((index + options.length - 1) % options.length);
    if (action === "down") setIndex((index + 1) % options.length);
    if (action === "confirm") choose(options[index]);
    if (action === "back") options[0].run();
  }

  const handler = useRef(handle);
  handler.current = handle;

  useEffect(() => {
    document.documentElement.classList.add("overlay-window");
    const load = () => {
      setNow(new Date());
      if (isTauri()) void invoke<Playing | null>("overlay_info").then(setPlaying);
    };
    load();
    const timer = setInterval(load, 1000);
    const onKey = (event: KeyboardEvent) => {
      const action = KEYS[event.key];
      if (!action) return;
      event.preventDefault();
      handler.current(action);
    };
    window.addEventListener("keydown", onKey);
    const stops = isTauri()
      ? [
          listen<Action>("overlay-input", (event) => handler.current(event.payload)),
          listen("overlay-shown", () => {
            load();
            if (keep.current) {
              keep.current = false;
              return;
            }
            setIndex(0);
            setAsking(null);
            setMessage("");
          }),
        ]
      : [];
    return () => {
      clearInterval(timer);
      window.removeEventListener("keydown", onKey);
      stops.forEach((stop) => void stop.then((off) => off()));
    };
  }, []);

  return (
    <aside className="guide" role="dialog" aria-label="Sobreposição">
      <time>{now.toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" })}</time>
      <h1>{playing?.title ?? "Nenhum jogo aberto"}</h1>
      {playing && <p>Nesta sessão: {duration(playing.seconds)}</p>}

      {asking ? (
        <>
          <p className="question">{asking.option.ask}</p>
          <button className={asking.yes ? "" : "focused"} onClick={() => setAsking(null)}>
            Cancelar
          </button>
          <button
            className={asking.yes ? "focused" : ""}
            onClick={() => {
              setAsking(null);
              asking.option.run();
            }}
          >
            {asking.option.label}
          </button>
        </>
      ) : (
        options.map((option, i) => (
          <button
            key={option.label}
            className={i === index ? "focused" : ""}
            onClick={() => {
              setIndex(i);
              choose(option);
            }}
          >
            {option.label}
          </button>
        ))
      )}

      {message && <p role="status">{message}</p>}
    </aside>
  );
}
