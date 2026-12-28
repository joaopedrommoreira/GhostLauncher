import { useEffect, useRef, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import type { Action } from "./useController";

type Item = { name: string; path: string; isFolder: boolean };
type Listing = { path: string | null; parent: string | null; items: Item[] };

const PAGE = 8;

/**
 * Escolher um .exe sem mouse. É um hook, e não um componente com controle próprio,
 * para que um aperto de botão nunca seja lido duas vezes.
 */
export function useFileBrowser(onPick: (path: string) => void) {
  const [listing, setListing] = useState<Listing | null>(null);
  const [index, setIndex] = useState(0);
  const [error, setError] = useState("");
  const current = useRef<HTMLLIElement>(null);

  useEffect(() => {
    // As chaves importam: em navegadores novos scrollIntoView devolve uma Promise,
    // e um efeito do React só pode devolver a função de limpeza.
    current.current?.scrollIntoView({ block: "nearest" });
  }, [index, listing]);

  async function go(path: string | null, from?: string | null) {
    if (!isTauri()) {
      setListing({ path: null, parent: null, items: [] });
      setError("Só dá para escolher arquivos no app instalado.");
      return;
    }
    try {
      const next = await invoke<Listing>("browse", { path });
      setListing(next);
      // Ao voltar, deixa marcada a pasta de onde se saiu.
      setIndex(Math.max(next.items.findIndex((item) => item.path === from), 0));
      setError("");
    } catch (reason) {
      setError(`Não consegui abrir essa pasta: ${reason}`);
    }
  }

  function close() {
    setListing(null);
    setError("");
  }

  function choose(item: Item) {
    if (item.isFolder) {
      void go(item.path);
    } else {
      close();
      onPick(item.path);
    }
  }

  function handle(action: Action) {
    if (!listing) return;
    const last = Math.max(listing.items.length - 1, 0);
    const move = (step: number) => setIndex((i) => Math.min(Math.max(i + step, 0), last));
    if (action === "up") move(-1);
    if (action === "down") move(1);
    if (action === "left") move(-PAGE);
    if (action === "right") move(PAGE);
    if (action === "confirm" && listing.items[index]) choose(listing.items[index]);
    if (action === "back") {
      if (listing.path === null) close();
      else void go(listing.parent, listing.path);
    }
    if (action === "menu") close();
  }

  const view = listing && (
    <div className="browser" role="dialog" aria-label="Adicionar jogo">
      <h2>Adicionar jogo</h2>
      <p>{listing.path ?? "Onde está o jogo?"}</p>
      {error && <p className="error">{error}</p>}
      <ul>
        {listing.items.map((item, i) => (
          <li
            key={item.path}
            ref={i === index ? current : undefined}
            className={i === index ? "focused" : ""}
            onClick={() => choose(item)}
          >
            {item.name}
            <small>{item.isFolder ? "pasta" : "programa"}</small>
          </li>
        ))}
        {listing.items.length === 0 && !error && <p>Nenhuma pasta ou .exe aqui. Aperte B para voltar.</p>}
      </ul>
      <footer>
        <span><kbd>A</kbd> Escolher</span>
        <span><kbd>B</kbd> Voltar</span>
        <span><kbd>Start</kbd> Cancelar</span>
      </footer>
    </div>
  );

  return {
    isOpen: listing !== null,
    /** Onde está o destaque; muda quando ele anda (para os sons). */
    spot: listing ? `${listing.path}|${index}` : "",
    open: () => void go(null),
    handle,
    view,
  };
}
