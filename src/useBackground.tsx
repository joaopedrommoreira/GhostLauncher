import { useEffect, useState } from "react";
import { convertFileSrc, invoke, isTauri } from "@tauri-apps/api/core";
import type { Game } from "./games";
import type { Action } from "./useController";

type Art = { url: string; thumb: string };
type Picker = { title: string; options: Art[]; index: number };

/**
 * O fundo fixo da tela: a arte de um jogo que a pessoa escolhe.
 * Não muda ao andar pela estante, para não pesar.
 */
export function useBackground(notify: (message: string) => void) {
  const [image, setImage] = useState<string | null>(null);
  const [picker, setPicker] = useState<Picker | null>(null);

  useEffect(() => {
    if (!isTauri()) return;
    invoke<string | null>("background")
      .then((path) => setImage(path ? convertFileSrc(path) : null))
      .catch((error) => notify(String(error)));
  }, []);

  async function choose(game: Game) {
    notify(`Procurando artes de ${game.title}…`);
    try {
      const options = await invoke<Art[]>("find_backgrounds", { appid: game.appid ?? null, title: game.title });
      if (options.length === 0) return notify(`O SteamGridDB não tem arte de fundo para ${game.title}.`);
      notify("");
      setPicker({ title: game.title, options, index: 0 });
    } catch (error) {
      notify(String(error));
    }
  }

  async function save(art: Art) {
    setPicker(null);
    notify("Baixando o fundo…");
    try {
      setImage(convertFileSrc(await invoke<string>("set_background", { url: art.url })));
      notify("Fundo trocado.");
    } catch (error) {
      notify(String(error));
    }
  }

  function remove() {
    invoke("remove_background")
      .then(() => setImage(null))
      .catch((error) => notify(String(error)));
  }

  function handle(action: Action) {
    if (!picker) return;
    const total = picker.options.length;
    const move = (step: number) => setPicker({ ...picker, index: (picker.index + step + total) % total });
    if (action === "left") move(-1);
    if (action === "right") move(1);
    if (action === "confirm") void save(picker.options[picker.index]);
    if (action === "back" || action === "menu") setPicker(null);
  }

  const view = picker ? (
    <div className="picker" role="dialog" aria-label="Escolher o fundo">
      <img src={picker.options[picker.index].thumb} alt="" />
      <div>
        <h2>Fundo de {picker.title}</h2>
        <p>
          Arte {picker.index + 1} de {picker.options.length}. Use esquerda e direita para ver as outras.
        </p>
        <p>
          <kbd>A</kbd> Usar esta <kbd>B</kbd> Cancelar
        </p>
      </div>
    </div>
  ) : null;

  const layer = image ? <div className="backdrop" style={{ backgroundImage: `url("${image}")` }} /> : null;

  return {
    isOpen: picker !== null,
    /** Onde está o destaque; muda quando ele anda (para os sons). */
    spot: picker ? String(picker.index) : "",
    hasImage: image !== null,
    choose,
    remove,
    handle,
    view,
    layer,
  };
}
