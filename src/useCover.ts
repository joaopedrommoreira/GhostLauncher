import { useEffect, useState } from "react";
import { convertFileSrc, invoke, isTauri } from "@tauri-apps/api/core";
import type { Game } from "./games";

/**
 * A capa do jogo escolhido: a da Steam e, se faltar ou falhar, a do SteamGridDB.
 * Só o jogo escolhido é procurado, para não baixar a biblioteca inteira de uma vez.
 */
export function useCover(game: Game | undefined, enabled: boolean) {
  const [broken, setBroken] = useState<Record<string, boolean>>({});
  /** null = o SteamGridDB não tem. */
  const [found, setFound] = useState<Record<string, string | null>>({});

  const original = game && !broken[game.id] ? game.cover : undefined;
  const source = original ?? (game ? found[game.id] ?? undefined : undefined);
  const wanted = enabled && game && !source && found[game.id] === undefined && game.source !== "Exemplo";

  useEffect(() => {
    if (!wanted || !isTauri()) return;
    const { id, appid, title } = game;
    // Espera um instante: quem está passando pela estante não dispara buscas.
    const timer = setTimeout(() => {
      invoke<string | null>("find_cover", { id, appid: appid ?? null, title })
        .then((path) => setFound((all) => ({ ...all, [id]: path ? convertFileSrc(path) : null })))
        // Sem conexão: tenta de novo na próxima vez que o jogo for escolhido.
        .catch(() => {});
    }, 300);
    return () => clearTimeout(timer);
  }, [wanted, game?.id]);

  return {
    source,
    failed: () => {
      if (game) setBroken((all) => ({ ...all, [game.id]: true }));
    },
    /** Depois de trocar a chave, procura de novo. */
    reset: () => setFound({}),
  };
}
