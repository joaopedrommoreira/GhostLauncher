import { useEffect, useRef, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import type { Game } from "./games";

type Achievement = { name: string; description: string; icon: string; unlocked: boolean; rarity: number };
type Achievements = { unlocked: number; list: Achievement[] };
/** "loading", um aviso em texto, ou a lista. */
export type AchievementState = "loading" | string | Achievements;

export type PageButton = { label: string; run: () => void };

export function useAchievements(appid: number | undefined): AchievementState {
  const [state, setState] = useState<AchievementState>("loading");
  useEffect(() => {
    if (appid === undefined || !isTauri()) return setState("");
    let cancelled = false;
    setState("loading");
    // Espera um instante: quem está trocando de jogo com LB e RB não dispara buscas.
    const timer = setTimeout(() => {
      invoke<Achievements | null>("game_achievements", { appid })
        .then((found) => {
          if (!cancelled) setState(found ?? "Entre na Steam em Configurações para ver suas conquistas.");
        })
        .catch((error) => {
          if (!cancelled) setState(String(error));
        });
    }, 300);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [appid]);
  return state;
}

/** Onde está o destaque: nos botões ou na grade de conquistas. */
export type PageFocus = { zone: "buttons" | "achievements"; button: number; item: number };

/** Conquistas por linha; a grade no CSS usa o mesmo número. */
const COLUMNS = 10;

/** Anda pela página como ela é desenhada: botões em cima, grade embaixo. */
export function movePage(
  focus: PageFocus,
  direction: "left" | "right" | "up" | "down",
  buttons: number,
  items: number,
): PageFocus {
  const { zone, button, item } = focus;
  const step = direction === "left" || direction === "up" ? -1 : 1;
  const sideways = direction === "left" || direction === "right";

  if (zone === "buttons") {
    if (sideways) return { ...focus, button: Math.min(Math.max(button + step, 0), buttons - 1) };
    return direction === "down" && items > 0 ? { ...focus, zone: "achievements" } : focus;
  }
  if (sideways) return { ...focus, item: Math.min(Math.max(item + step, 0), items - 1) };
  if (direction === "up") {
    return item < COLUMNS ? { ...focus, zone: "buttons" } : { ...focus, item: item - COLUMNS };
  }
  // A última linha pode ser mais curta: cai na última conquista.
  const onLastRow = Math.floor(item / COLUMNS) === Math.floor((items - 1) / COLUMNS);
  return onLastRow ? focus : { ...focus, item: Math.min(item + COLUMNS, items - 1) };
}

type Props = {
  game: Game;
  cover: string | undefined;
  onCoverError: () => void;
  facts: { label: string; value: string }[];
  /** Porcentagem baixada; undefined = não está baixando. */
  progress: number | undefined;
  favorite: boolean;
  buttons: PageButton[];
  focus: PageFocus;
  onFocus: (focus: PageFocus) => void;
  achievements: AchievementState;
};

export function GamePage(props: Props) {
  const { game, cover, onCoverError, facts, progress, favorite, buttons, focus, onFocus, achievements } = props;
  const [heroFailed, setHeroFailed] = useState<number>();
  const browsing = focus.zone === "achievements";

  return (
    <div
      className="page"
      role="dialog"
      aria-label={game.title}
      style={{ "--game": game.color, "--columns": COLUMNS } as React.CSSProperties}
    >
      {/* Sem arte larga, fica só a cor do jogo. */}
      <div className="hero">
        {game.appid !== undefined && heroFailed !== game.appid && (
          <img
            key={game.appid}
            src={`https://shared.steamstatic.com/store_item_assets/steam/apps/${game.appid}/library_hero.jpg`}
            alt=""
            onError={() => setHeroFailed(game.appid)}
          />
        )}
      </div>

      <section className="summary">
        <div className="poster">
          {cover ? <img key={cover} src={cover} alt="" onError={onCoverError} /> : <span>{game.title}</span>}
        </div>
        <div>
          <h1>{game.title}</h1>
          {favorite && <p className="favorite">★ Favorito</p>}
          <dl>
            {facts.map((fact) => (
              <div key={fact.label}>
                <dt>{fact.label}</dt>
                <dd>{fact.value}</dd>
              </div>
            ))}
          </dl>
          {progress !== undefined && <progress max={100} value={progress} aria-label="Download" />}
          <div className="actions">
            {buttons.map((button, i) => (
              <button
                key={i}
                className={!browsing && i === focus.button ? "focused" : ""}
                onClick={() => {
                  onFocus({ ...focus, zone: "buttons", button: i });
                  button.run();
                }}
              >
                {button.label}
              </button>
            ))}
          </div>
        </div>
      </section>

      <AchievementShelf state={achievements} focus={focus} onFocus={onFocus} />

      <footer>
        {!browsing && <span><kbd>A</kbd> Escolher</span>}
        <span><kbd>B</kbd> {browsing ? "Voltar aos botões" : "Voltar à estante"}</span>
        <span><kbd>Y</kbd> {favorite ? "Tirar dos favoritos" : "Favoritar"}</span>
        <span><kbd>LB</kbd> <kbd>RB</kbd> Trocar de jogo</span>
      </footer>
    </div>
  );
}

function AchievementShelf({ state, focus, onFocus }: { state: AchievementState } & Pick<Props, "focus" | "onFocus">) {
  const browsing = focus.zone === "achievements";
  const current = useRef<HTMLLIElement>(null);
  useEffect(() => {
    current.current?.scrollIntoView({ block: "nearest" });
  }, [focus.item, state]);

  if (typeof state === "string" || state.list.length === 0) {
    const message =
      state === "loading"
        ? "Buscando conquistas…"
        : typeof state === "object"
          ? "Este jogo não tem conquistas."
          : state || "As conquistas aparecem só em jogos da Steam.";
    return (
      <section className="achievements">
        <h2>Conquistas</h2>
        <p>{message}</p>
      </section>
    );
  }

  const { list, unlocked } = state;
  // A lista vem com as suas primeiro, da mais comum para a mais rara.
  const highlight = list[Math.max(unlocked - 1, 0)];
  const shown = browsing ? list[Math.min(focus.item, list.length - 1)] : highlight;
  const heading = browsing ? "" : unlocked > 0 ? "Sua conquista mais rara" : "Boa para começar";

  return (
    <section className="achievements">
      <h2>
        Conquistas{" "}
        <span>
          {unlocked} de {list.length}
        </span>
      </h2>
      <progress max={list.length} value={unlocked} aria-label="Conquistas desbloqueadas" />
      <div className="trophies">
        <ul>
          {list.map((item, i) => (
            <li
              key={item.icon + i}
              ref={i === focus.item ? current : undefined}
              className={`${item.unlocked ? "" : "locked"}${browsing && i === focus.item ? " focused" : ""}`}
              onClick={() => onFocus({ ...focus, zone: "achievements", item: i })}
            >
              <img src={item.icon} alt={item.name} loading="lazy" />
            </li>
          ))}
        </ul>
        <div className="trophy" aria-live="polite">
          {heading && <p>{heading}</p>}
          <h3>{shown.name}</h3>
          {shown.description && <p>{shown.description}</p>}
          <p className={shown.unlocked ? "unlocked" : ""}>
            {shown.unlocked ? "Desbloqueada" : "Ainda falta"}.{" "}
            {shown.rarity.toLocaleString("pt-BR", { maximumFractionDigits: 1 })}% dos jogadores têm.
          </p>
        </div>
      </div>
    </section>
  );
}
