import { convertFileSrc, invoke, isTauri } from "@tauri-apps/api/core";
import { SAMPLE_GAMES, type Game } from "./games";

type SteamGame = {
  appid: number;
  title: string;
  minutes: number;
  lastPlayed: number | null;
  cover: string | null;
  download?: { done: number; total: number; paused: boolean } | null;
};

type ManualGame = {
  id: string;
  title: string;
  seconds: number;
  lastPlayed: number | null;
};

export type Library = {
  games: Game[];
  /** Aviso para mostrar na tela; vazio quando está tudo certo. */
  warning: string;
};

const COLORS = ["#e8b23a", "#3fa7a0", "#c8547a", "#6c7be0", "#d9663f", "#5aa86a", "#a06cd5", "#4a90c8"];

function daysSince(seconds: number | null) {
  if (seconds === null) return null;
  const midnight = (date: Date) => new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
  return Math.max(0, Math.round((midnight(new Date()) - midnight(new Date(seconds * 1000))) / 86_400_000));
}

function colorFor(text: string) {
  const sum = [...text].reduce((total, char) => total + char.charCodeAt(0), 0);
  return COLORS[sum % COLORS.length];
}

function fromSteam(game: SteamGame): Game {
  return {
    id: `steam:${game.appid}`,
    appid: game.appid,
    title: game.title,
    source: "Steam",
    hours: Math.round(game.minutes / 60),
    lastPlayed: daysSince(game.lastPlayed),
    color: COLORS[game.appid % COLORS.length],
    cover: game.cover ? convertFileSrc(game.cover) : undefined,
    installed: !game.download,
    download: game.download ?? undefined,
  };
}

type OwnedGame = {
  appid: number;
  name: string;
  playtime_forever: number;
  rtime_last_played: number;
};

function fromOwned(game: OwnedGame): Game {
  return {
    ...fromSteam({
      appid: game.appid,
      title: game.name,
      minutes: game.playtime_forever,
      lastPlayed: game.rtime_last_played || null,
      cover: null,
    }),
    installed: false,
    cover: `https://shared.steamstatic.com/store_item_assets/steam/apps/${game.appid}/library_600x900.jpg`,
  };
}

type EpicGame = { app: string; title: string; cover: string | null; installed: boolean };

/** A Epic não informa horas aqui. */
function fromEpic(game: EpicGame): Game {
  return {
    id: `epic:${game.app}`,
    epicId: game.app,
    title: game.title,
    source: "Epic",
    hours: 0,
    lastPlayed: null,
    color: "#121212",
    cover: game.cover ?? undefined,
    installed: game.installed,
  };
}

function fromManual(game: ManualGame): Game {
  return {
    id: game.id,
    title: game.title,
    source: "Manual",
    hours: Math.round(game.seconds / 3600),
    lastPlayed: daysSince(game.lastPlayed),
    color: colorFor(game.title),
  };
}

export async function loadLibrary(): Promise<Library> {
  if (!isTauri()) return { games: SAMPLE_GAMES, warning: "Prévia no navegador, com jogos de exemplo." };

  const [steam, manual, owned, hidden, epic] = await Promise.allSettled([
    invoke<SteamGame[] | null>("list_games"),
    invoke<ManualGame[]>("manual_games"),
    invoke<OwnedGame[]>("owned_games"),
    invoke<number[]>("hidden_games"),
    invoke<EpicGame[]>("epic_games"),
  ]);
  const installed = steam.status === "fulfilled" ? (steam.value ?? []) : [];
  const onDisk = new Set(installed.map((g) => g.appid));
  const concealed = new Set(hidden.status === "fulfilled" ? (hidden.value ?? []) : []);
  const games = [
    ...installed
      .filter((g) => !concealed.has(g.appid))
      .map((g) => {
        // As horas da conta incluem o que foi jogado em outros PCs.
        const account = (owned.status === "fulfilled" ? (owned.value ?? []) : []).find((o) => o.appid === g.appid);
        const lastPlayed = Math.max(g.lastPlayed ?? 0, account?.rtime_last_played ?? 0) || null;
        return fromSteam({ ...g, lastPlayed, minutes: Math.max(g.minutes, account?.playtime_forever ?? 0) });
      }),
    ...(owned.status === "fulfilled" ? (owned.value ?? []) : [])
      .filter((g) => !onDisk.has(g.appid) && !concealed.has(g.appid) && g.name)
      .map(fromOwned),
    ...(manual.status === "fulfilled" ? manual.value.map(fromManual) : []),
    ...(epic.status === "fulfilled" ? (epic.value ?? []).map(fromEpic) : []),
  ].sort((a, b) => a.title.localeCompare(b.title, "pt-BR"));

  const errors = [steam, manual, owned, epic].flatMap((r) => (r.status === "rejected" ? [String(r.reason)] : []));
  if (errors.length) return { games, warning: `Não consegui ler parte da biblioteca: ${errors.join("; ")}` };
  return { games, warning: "" };
}

export const launch = (game: Game) => {
  if (game.epicId) return invoke(game.installed === false ? "epic_install" : "epic_launch", { id: game.epicId });
  if (game.appid === undefined) return invoke("launch_manual", { id: game.id });
  if (game.download) return invoke("show_downloads");
  return invoke(game.installed === false ? "install_game" : "launch_game", { appid: game.appid });
};

export const uninstall = (appid: number) => invoke("uninstall_game", { appid });

export const removeGame = (id: string) => invoke("remove_game", { id });
