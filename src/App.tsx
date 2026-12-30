import { useEffect, useRef, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { siEpicgames, siSteam } from "simple-icons";
import type { Game } from "./games";
import { launch, loadLibrary, removeGame, uninstall, type Library } from "./library";
import { useController, type Action } from "./useController";
import { ConnectionIcons } from "./ConnectionIcons";
import { useFileBrowser } from "./FileBrowser";
import { EpicLogin, SteamLogin } from "./SteamLogin";
import { SGDB_PAGE, STORES, StoreScreen, type Store } from "./Stores";
import { useCover } from "./useCover";
import { useAppUpdate } from "./useAppUpdate";
import { ModManager, useModManager } from "./ModManager";
import { useBackground } from "./useBackground";
import { jumpLetter, letterOf } from "./letters";
import { useSettings } from "./Settings";
import { useUserData } from "./UserData";
import { GamePage, movePage, useAchievements, type PageButton, type PageFocus } from "./GamePage";
import { expectChange, play as playSound, screenChanged, setSoundEnabled } from "./sound";
import "./App.css";

const SHELVES = ["Todos", "Instalados", "Mod Manager", "Favoritos", "Lojas"] as const;
type Shelf = (typeof SHELVES)[number];
const FAVORITES_KEY = "favoritos";
const SOUNDS_KEY = "sons";

type Overlay = { options: { label: string; run?: () => void }[]; title?: string; index: number };

function gamesOn(all: Game[], shelf: Shelf, favorites: string[]): Game[] {
  if (shelf === "Lojas" || shelf === "Mod Manager") return [];
  if (shelf === "Favoritos") return all.filter((g) => favorites.includes(g.id));
  if (shelf === "Instalados") return all.filter((g) => g.installed !== false || g.download);
  return all;
}

function emptyText(shelf: Shelf): [string, string] {
  if (shelf === "Favoritos") return ["Estante vazia", "Volte para Todos e aperte Y em um jogo para guardá-lo aqui."];
  if (shelf === "Instalados") return ["Nada instalado", "Em Todos, aperte A em um jogo da Steam para instalar."];
  return ["Sua estante está vazia", "Aperte Start e escolha Adicionar jogo."];
}

const gigabytes = (bytes: number) => (bytes / 1024 ** 3).toLocaleString("pt-BR", { maximumFractionDigits: 1 });

function percent(download: NonNullable<Game["download"]>) {
  return download.total > 0 ? Math.min(100, Math.floor((download.done / download.total) * 100)) : 0;
}

function downloadText(download: NonNullable<Game["download"]>) {
  const { done, total, paused } = download;
  if (total === 0) return paused ? "Download pausado" : "Na fila da Steam";
  if (done >= total) return "Instalando";
  const amount = `${percent(download)}% (${gigabytes(done)} de ${gigabytes(total)} GB)`;
  return `${paused ? "Download pausado em" : "Baixando"} ${amount}`;
}

function lastPlayedText(days: number | null) {
  if (days === null) return "Nunca jogado";
  if (days === 0) return "Jogado hoje";
  if (days === 1) return "Jogado ontem";
  return `Jogado há ${days} dias`;
}

function useClock() {
  const [now, setNow] = useState(new Date());
  useEffect(() => {
    const timer = setInterval(() => setNow(new Date()), 10_000);
    return () => clearInterval(timer);
  }, []);
  return now.toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
}

export default function App() {
  const [shelf, setShelf] = useState<Shelf>("Todos");
  const [index, setIndex] = useState(0);
  const [overlay, setOverlay] = useState<Overlay | null>(null);
  const [notice, setNotice] = useState("");
  const [favorites, setFavorites] = useState<string[]>(() =>
    JSON.parse(localStorage.getItem(FAVORITES_KEY) ?? "[]"),
  );
  const [sounds, setSounds] = useState(() => localStorage.getItem(SOUNDS_KEY) !== "false");
  const [library, setLibrary] = useState<Library | null>(null);
  const clock = useClock();
  /** Nome da conta Steam conectada; null = ninguém entrou. */
  const [account, setAccount] = useState<string | null>(null);
  const [loggingIn, setLoggingIn] = useState(false);
  const [epicAccount, setEpicAccount] = useState<string | null>(null);
  const [epicLoggingIn, setEpicLoggingIn] = useState(false);

  useEffect(() => {
    if (!isTauri()) return;
    invoke<string | null>("epic_account")
      .then(setEpicAccount)
      .catch((error) => setNotice(String(error)));
    const stop = listen<string>("epic-error", (event) => setNotice(event.payload));
    return () => void stop.then((off) => off());
  }, []);

  useEffect(() => {
    if (!isTauri()) return;
    invoke<string | null>("steam_account")
      .then(setAccount)
      .catch((error) => setNotice(String(error)));
  }, []);

  const refresh = () =>
    loadLibrary().then((next) => {
      setLibrary(next);
      return next;
    });

  // Relê ao voltar para o launcher ou quando um jogo manual fecha.
  useEffect(() => {
    void refresh();
    const onFocus = () => void refresh();
    window.addEventListener("focus", onFocus);
    const unlisten = isTauri() ? listen("library-changed", onFocus) : undefined;
    return () => {
      window.removeEventListener("focus", onFocus);
      void unlisten?.then((stop) => stop());
    };
  }, []);

  const downloading = library?.games.some((g) => g.download) ?? false;
  useEffect(() => {
    if (!downloading) return;
    const timer = setInterval(() => void refresh(), 5000);
    return () => clearInterval(timer);
  }, [downloading]);

  /** Progresso em tempo real, por appid; vazio = usar o que a Steam gravou em disco. */
  const [live, setLive] = useState<Record<number, NonNullable<Game["download"]>>>({});
  useEffect(() => {
    if (!downloading) return;
    let stopped = false;
    let timer: ReturnType<typeof setTimeout>;
    const poll = async () => {
      let wait = 3000;
      try {
        const list = await invoke<({ appid: number } & NonNullable<Game["download"]>)[]>("download_progress");
        if (!stopped) setLive(Object.fromEntries(list.map((p) => [p.appid, p])));
      } catch {
        // Sem a consulta, fica o número do disco; tenta de novo sem insistir.
        if (!stopped) setLive({});
        wait = 30_000;
      }
      if (!stopped) timer = setTimeout(() => void poll(), wait);
    };
    void poll();
    return () => {
      stopped = true;
      clearTimeout(timer);
      setLive({});
    };
  }, [downloading]);

  const withLive = (library?.games ?? []).map((g) =>
    g.download && g.appid !== undefined && live[g.appid] ? { ...g, download: live[g.appid] } : g,
  );
  const games = gamesOn(withLive, shelf, favorites);
  const selected = Math.min(index, Math.max(games.length - 1, 0));
  const game = games[selected];

  const inStores = shelf === "Lojas";
  const inMods = shelf === "Mod Manager";
  const mods = useModManager(inMods, setNotice);
  const storeIndex = Math.min(index, STORES.length - 1);
  /** A loja aberta por cima do launcher. */
  const [store, setStore] = useState<Store | null>(null);

  function openStore(target: Store) {
    if (!isTauri()) return setNotice("As lojas abrem só dentro do app.");
    setStore(target);
    invoke("store_open", { id: target.id }).catch((error) => {
      setStore(null);
      setNotice(String(error));
    });
  }

  function leaveStore() {
    invoke("store_close").then(refresh).catch((error) => setNotice(String(error)));
  }

  useEffect(() => {
    if (!isTauri()) return;
    const stops = [listen("store-closed", () => setStore(null)), listen("store-leave", leaveStore)];
    return () => stops.forEach((stop) => void stop.then((off) => off()));
  }, []);

  /** A página de um jogo aberto e o que está em destaque nela. */
  const [page, setPage] = useState<({ id: string } & PageFocus) | null>(null);
  // Pelo id: a ordem da estante pode mudar enquanto a página está aberta.
  const pageGame = page ? withLive.find((g) => g.id === page.id) : undefined;
  const achievements = useAchievements(pageGame?.source === "Steam" ? pageGame.appid : undefined);

  const [hasCoverKey, setHasCoverKey] = useState(false);
  useEffect(() => {
    if (!isTauri()) return;
    invoke<boolean>("sgdb_status").then(setHasCoverKey).catch(() => {});
  }, []);
  const cover = useCover(pageGame ?? game, hasCoverKey);
  const backdrop = useBackground(setNotice);

  /** Vale na hora, para a própria escolha já sair com ou sem som. */
  function chooseSounds(on: boolean) {
    setSoundEnabled(on);
    setSounds(on);
  }
  useEffect(() => setSoundEnabled(sounds), []);

  // Os favoritos moram no AppData, para entrarem no backup. Os que já existiam vêm do localStorage.
  const [preferencesRead, setPreferencesRead] = useState(false);
  useEffect(() => {
    if (!isTauri()) return;
    invoke<{ favorites?: string[]; sounds?: boolean } | null>("load_preferences")
      .then((saved) => {
        if (saved) {
          setFavorites(saved.favorites ?? []);
          chooseSounds(saved.sounds ?? true);
        }
        setPreferencesRead(true);
      })
      .catch((error) => setNotice(String(error)));
  }, []);
  useEffect(() => {
    localStorage.setItem(FAVORITES_KEY, JSON.stringify(favorites));
    localStorage.setItem(SOUNDS_KEY, String(sounds));
    // Só grava depois de ler, para não apagar o que está no disco.
    if (preferencesRead) {
      invoke("save_preferences", { value: { favorites, sounds } }).catch((error) => setNotice(String(error)));
    }
  }, [favorites, sounds, preferencesRead]);

  useEffect(() => {
    if (!notice) return;
    const timer = setTimeout(() => setNotice(""), 3000);
    return () => clearTimeout(timer);
  }, [notice]);

  const browser = useFileBrowser(async (path) => {
    try {
      const id = await invoke<string>("add_game", { path });
      const next = await refresh();
      const position = next.games.findIndex((g) => g.id === id);
      setShelf("Todos");
      setIndex(Math.max(position, 0));
      setNotice(`${next.games[position]?.title ?? "Jogo"} está na estante.`);
    } catch (error) {
      setNotice(`Não consegui adicionar: ${error}`);
    }
  });

  /** Roda um comando das configurações e avisa o resultado. */
  const command = (name: string, done: string, after?: () => void) => () => {
    setNotice("Um instante…");
    void invoke(name)
      .then(() => {
        setNotice(done);
        after?.();
      })
      .catch((error) => setNotice(String(error)));
  };

  /** A janela é da Steam: a resposta só vem quando a pessoa entra ou desiste. */
  function loginSteam() {
    if (!isTauri()) return setNotice("Só dá para entrar na Steam dentro do app.");
    setLoggingIn(true);
    invoke<string | null>("steam_login")
      .then((name) => {
        if (name === null) return;
        setAccount(name);
        setNotice("Conectado à Steam. Buscando seus jogos…");
        void refresh();
      })
      .catch((error) => setNotice(String(error)))
      .finally(() => setLoggingIn(false));
  }

  function loginEpic() {
    if (!isTauri()) return setNotice("Só dá para entrar na Epic dentro do app.");
    setEpicLoggingIn(true);
    invoke<string | null>("epic_login")
      .then((name) => {
        if (name === null) return;
        setEpicAccount(name);
        setNotice("Conectado à Epic. A lista pode levar um minuto na primeira vez.");
        void refresh();
      })
      .catch((error) => setNotice(String(error)))
      .finally(() => setEpicLoggingIn(false));
  }

  // Ao fechar a página da chave, já tenta colar o que foi copiado nela.
  const lastStore = useRef<string | undefined>(undefined);
  useEffect(() => {
    const closed = !store && lastStore.current === SGDB_PAGE.id;
    lastStore.current = store?.id;
    if (!closed) return;
    invoke("sgdb_paste_key")
      .then(() => {
        setHasCoverKey(true);
        cover.reset();
        setNotice("Chave salva. Buscando capas…");
      })
      .catch(() => setNotice("Nenhuma chave copiada. Copie com Y e escolha Colar chave."));
  }, [store]);

  const userData = useUserData(setNotice);

  const appUpdate = useAppUpdate(setNotice);
  const newVersion = appUpdate.version?.available;
  // Pergunta uma vez por versão; o destaque começa em "Depois".
  useEffect(() => {
    if (!newVersion) return;
    setOverlay({
      index: 0,
      title: `O GhostLauncher ${newVersion} está disponível.`,
      options: [{ label: "Depois" }, { label: "Atualizar agora", run: appUpdate.install }],
    });
  }, [newVersion]);

  const settings = useSettings(
    [
      {
        title: "Contas",
        heading: "Contas",
        note: [
          account === null ? "Steam desconectada." : `Steam conectada${account ? ` como ${account}` : ""}.`,
          epicAccount === null
            ? "Epic desconectada: só aparecem os jogos instalados."
            : `Epic conectada${epicAccount ? ` como ${epicAccount}` : ""}.`,
        ].join(" "),
        items: [
          account === null
            ? { id: "entrar", label: "Entrar na Steam", run: loginSteam }
            : {
                id: "sair",
                label: "Sair da Steam",
                run: command("steam_logout", "Você saiu da Steam.", () => {
                  setAccount(null);
                  void refresh();
                }),
              },
          epicAccount === null
            ? {
                id: "entrar-epic",
                label: "Entrar na Epic",
                run: () => {},
                confirm: { text: "Aviso de risco: a Epic não oferece acesso oficial para outros programas. Você digita a senha só no site dela, mas o launcher se apresenta como o app da Epic, como fazem o Playnite e o Heroic. A Epic pode considerar isso contra os termos e limitar ou bloquear a conta. Continuar?", yes: "Entrar mesmo assim", run: loginEpic },
              }
            : {
                id: "sair-epic",
                label: "Sair da Epic",
                run: command("epic_logout", "Você saiu da Epic.", () => {
                  setEpicAccount(null);
                  void refresh();
                }),
              },
        ],
      },
      {
        title: "Capas",
        heading: "SteamGridDB",
        note: hasCoverKey
          ? "Chave configurada."
          : "Sem chave. Abra a página, entre, copie a sua chave com Y e aperte Start.",
        items: [
          {
            id: "pagina",
            label: "Abrir a página da chave",
            run: () => openStore(SGDB_PAGE),
          },
          {
            id: "colar",
            label: "Colar chave",
            run: command("sgdb_paste_key", "Chave salva. Buscando capas…", () => {
              setHasCoverKey(true);
              cover.reset();
            }),
          },
          ...(hasCoverKey
            ? [
                {
                  id: "remover",
                  label: "Remover chave",
                  run: command("sgdb_remove_key", "Chave removida.", () => setHasCoverKey(false)),
                },
              ]
            : []),
        ],
        controls: {
          title: "Na página, o controle vira mouse",
          list: [
            { button: "Analógico esquerdo", does: "Mover o mouse" },
            { button: "Analógico direito", does: "Rolar a página" },
            { button: "A", does: "Clicar. Segure e mova para selecionar" },
            { button: "X", does: "Dois cliques, para selecionar a chave" },
            { button: "Y", does: "Copiar" },
            { button: "B", does: "Botão direito" },
            { button: "LB", does: "Página anterior" },
            { button: "RB", does: "Teclado na tela" },
            { button: "Start", does: "Voltar ao launcher e colar a chave" },
          ],
        },
      },
      {
        title: "Sons",
        heading: "Sons do launcher",
        note: "Tocam ao andar pelos jogos e menus e ao abrir um jogo.",
        items: [
          { id: "ligados", label: "Ligados", checked: sounds, run: () => chooseSounds(true) },
          { id: "desligados", label: "Desligados", checked: !sounds, run: () => chooseSounds(false) },
        ],
      },
      {
        title: "Aparência",
        heading: "Imagem de fundo",
        note: "A arte vem do SteamGridDB. Para usar a de outro jogo, pare nele na estante e volte aqui.",
        items: [
          ...(game && game.source !== "Exemplo"
            ? [{ id: "arte", label: `Usar arte de ${game.title}`, run: () => void backdrop.choose(game) }]
            : []),
          ...(backdrop.hasImage ? [{ id: "tirar", label: "Tirar o fundo", run: backdrop.remove }] : []),
        ],
      },
      {
        title: "Dados do usuário",
        heading: "Backup",
        note: "Leve jogos, favoritos, capas, conquistas, fundo e chave para outra instalação. Os logins da Steam e da Epic ficam de fora, por segurança.",
        items: [
          { id: "exportar", label: "Exportar dados", run: userData.startExport },
          { id: "importar", label: "Importar dados", run: userData.startImport },
        ],
      },
    ],
    setNotice,
    appUpdate,
  );

  /** A letra mostrada grande logo depois de um pulo. */
  const [letter, setLetter] = useState("");
  useEffect(() => {
    if (!letter) return;
    const timer = setTimeout(() => setLetter(""), 900);
    return () => clearTimeout(timer);
  }, [letter, index]);

  function goToLetter(step: 1 | -1) {
    const titles = games.map((g) => g.title);
    const target = jumpLetter(titles, selected, step);
    setIndex(target);
    setLetter(letterOf(titles[target]));
  }

  function changeShelf(step: number) {
    const next = (SHELVES.indexOf(shelf) + step + SHELVES.length) % SHELVES.length;
    setShelf(SHELVES[next]);
    setIndex(0);
  }

  function openMenu() {
    setOverlay({
      index: 0,
      options: [
        { label: "Voltar aos jogos" },
        { label: "Adicionar jogo", run: browser.open },
        { label: "Configurações", run: settings.open },
        { label: "Desligar ou reiniciar", run: openPower },
        {
          label: "Fechar o launcher",
          run: () =>
            void getCurrentWindow()
              .close()
              .catch(() => setNotice("Só dá para fechar dentro do app instalado.")),
        },
      ],
    });
  }

  /** O destaque começa em cancelar: um A apertado sem querer não desliga nada. */
  function openPower() {
    const power = (command: string) => () =>
      void invoke(command).catch((error) => setNotice(String(error)));
    setOverlay({
      index: 0,
      title: "O que não estiver salvo será perdido.",
      options: [
        { label: "Cancelar" },
        { label: "Reiniciar o PC", run: power("reboot_pc") },
        { label: "Desligar o PC", run: power("shutdown_pc") },
      ],
    });
  }

  /** O botão da aba: instala (depois de confirmar) ou abre o Vortex. */
  function useMods() {
    if (mods.installing) return;
    if (mods.installed) return mods.open();
    setOverlay({
      index: 0,
      title: "Baixar e instalar o Vortex? São cerca de 370 MB, e o Windows vai pedir permissão de administrador.",
      options: [{ label: "Instalar", run: mods.install }, { label: "Cancelar" }],
    });
  }

  function confirmRemoval(target: Game) {
    setOverlay({
      index: 0,
      title: `Tirar ${target.title} da estante? O jogo continua no seu PC.`,
      options: [
        { label: "Cancelar" },
        {
          label: "Tirar da estante",
          run: () =>
            void removeGame(target.id)
              .then(() => {
                setFavorites((list) => list.filter((id) => id !== target.id));
                return refresh();
              })
              .catch((error) => setNotice(`Não consegui remover: ${error}`)),
        },
      ],
    });
  }

  function confirmUninstall(target: Game) {
    if (target.source === "Epic") {
      return setOverlay({
        index: 0,
        title: `Desinstalar ${target.title}? A Epic pode pedir a confirmação: analógico move o mouse, A clica, B cancela e Start volta para cá.`,
        options: [
          { label: "Cancelar" },
          {
            label: "Abrir a Epic",
            run: () => void invoke("epic_uninstall", { id: target.epicId }).catch((error) => setNotice(String(error))),
          },
        ],
      });
    }
    setOverlay({
      index: 0,
      title: `Desinstalar ${target.title}? A Steam pede a confirmação: analógico move o mouse, A clica, B cancela e Start volta para cá.`,
      options: [
        { label: "Cancelar" },
        {
          label: "Abrir a Steam",
          run: () =>
            void uninstall(target.appid!).catch((error) =>
              setNotice(`Não consegui desinstalar ${target.title}: ${error}`),
            ),
        },
      ],
    });
  }

  function start(target: Game) {
    setNotice(
      target.source === "Epic" && target.installed === false
        ? `Pedindo à Epic para instalar ${target.title}…`
        : target.download
        ? "Abrindo os downloads da Steam…"
        : target.installed === false
          ? `Pedindo à Steam para instalar ${target.title}…`
          : `Abrindo ${target.title}…`,
    );
    // Baixar e ver downloads abrem a Steam, não o jogo.
    playSound(target.download || target.installed === false ? "select" : "launch");
    launch(target).catch((error) => {
      playSound("error");
      setNotice(`Não consegui abrir ${target.title}: ${error}`);
    });
  }

  /** A janela de instalação é da Steam: avisa antes como usar o controle nela. */
  function confirmInstall(target: Game) {
    const shop = target.source === "Epic" ? "Epic" : "Steam";
    setOverlay({
      index: 0,
      title: `Instalar ${target.title}? Na janela da ${shop}, o analógico move o mouse, A clica, B cancela e Start volta para cá.`,
      options: [{ label: `Abrir a ${shop}`, run: () => start(target) }, { label: "Cancelar" }],
    });
  }

  function toggleFavorite(target: Game) {
    playSound(favorites.includes(target.id) ? "unfavorite" : "favorite");
    setFavorites((list) =>
      list.includes(target.id) ? list.filter((id) => id !== target.id) : [...list, target.id],
    );
  }

  /** O botão principal da página: jogar, baixar ou acompanhar o download. */
  function play(target: Game) {
    if (target.source === "Exemplo") {
      playSound("error");
      setNotice(`${target.title} é um exemplo e não pode ser aberto.`);
    } else if (target.installed === false && !target.download) confirmInstall(target);
    else start(target);
  }

  function pageButtons(target: Game): PageButton[] {
    const buttons = [
      {
        label: target.download ? "Ver downloads" : target.installed === false ? "Baixar" : "Jogar",
        run: () => play(target),
      },
      {
        label: favorites.includes(target.id) ? "Tirar dos favoritos" : "Favoritar",
        run: () => toggleFavorite(target),
      },
    ];
    if ((target.source === "Steam" || target.source === "Epic") && target.installed) {
      buttons.push({ label: "Desinstalar", run: () => confirmUninstall(target) });
    }
    if (target.source === "Manual") {
      buttons.push({ label: "Tirar da estante", run: () => confirmRemoval(target) });
    }
    return buttons;
  }

  function facts(target: Game) {
    const { hours, lastPlayed } = target;
    const never = hours === 0 && lastPlayed === null;
    const played = never ? "Nada ainda" : hours > 0 ? `${hours.toLocaleString("pt-BR")} h` : "Menos de 1 h";
    // A Epic não informa as horas.
    const list = target.source === "Epic" ? [] : [{ label: "Tempo jogado", value: played }];
    // A Steam às vezes informa as horas sem a data: aí não dizemos nada.
    if (lastPlayed !== null) {
      const when = lastPlayed === 0 ? "Hoje" : lastPlayed === 1 ? "Ontem" : `Há ${lastPlayed} dias`;
      list.push({ label: "Última vez", value: when });
    }
    const here = target.download
      ? downloadText(target.download)
      : target.installed === false
        ? "Não instalado"
        : "Instalado";
    return [...list, { label: "Neste PC", value: here }];
  }

  function openPage(target: Game) {
    setPage({ id: target.id, zone: "buttons", button: 0, item: 0 });
  }

  /** Volta para a estante no jogo que estava aberto, mesmo se a ordem mudou. */
  function closePage() {
    const position = games.findIndex((g) => g.id === page?.id);
    if (position >= 0) setIndex(position);
    setPage(null);
  }

  function changePageGame(step: 1 | -1) {
    const position = games.findIndex((g) => g.id === page?.id);
    // O jogo pode ter saído da estante (dos favoritos, por exemplo): o seguinte tomou o lugar dele.
    const target = position >= 0 ? position + step : step === 1 ? selected : selected - 1;
    if (!games[target]) return;
    setIndex(target);
    openPage(games[target]);
  }

  function choose(option: number) {
    const chosen = overlay?.options[option];
    setOverlay(null);
    chosen?.run?.();
  }

  function onAction(action: Action) {
    if (loggingIn) {
      if (action === "back" || action === "menu") void invoke("steam_login_cancel").catch(() => {});
      return;
    }
    if (epicLoggingIn) {
      if (action === "back" || action === "menu") void invoke("epic_login_cancel").catch(() => {});
      return;
    }
    if (store) {
      if (action === "back" || action === "menu") leaveStore();
      return;
    }
    if (browser.isOpen) return browser.handle(action);
    if (backdrop.isOpen) return backdrop.handle(action);
    if (overlay) {
      const last = overlay.options.length - 1;
      if (action === "up") setOverlay({ ...overlay, index: Math.max(overlay.index - 1, 0) });
      if (action === "down") setOverlay({ ...overlay, index: Math.min(overlay.index + 1, last) });
      if (action === "confirm") choose(overlay.index);
      if (action === "back" || action === "menu") setOverlay(null);
      return;
    }
    if (userData.isOpen) return userData.handle(action);
    if (settings.isOpen) return settings.handle(action);
    if (page) {
      if (!pageGame) return setPage(null);
      const buttons = pageButtons(pageGame);
      const focus = { ...page, button: Math.min(page.button, buttons.length - 1) };
      const items = typeof achievements === "object" ? achievements.list.length : 0;
      if (action === "left" || action === "right" || action === "up" || action === "down") {
        setPage({ id: page.id, ...movePage(focus, action, buttons.length, items) });
      }
      if (action === "back") {
        if (page.zone === "achievements") setPage({ ...page, zone: "buttons" });
        else closePage();
      }
      if (action === "confirm" && page.zone === "buttons") buttons[focus.button].run();
      if (action === "prevShelf") changePageGame(-1);
      if (action === "nextShelf") changePageGame(1);
      if (action === "favorite") toggleFavorite(pageGame);
      return;
    }
    if (action === "menu") openMenu();
    if (action === "prevShelf") changeShelf(-1);
    if (action === "nextShelf") changeShelf(1);
    if (inStores) {
      if (action === "left") setIndex(Math.max(storeIndex - 1, 0));
      if (action === "right") setIndex(Math.min(storeIndex + 1, STORES.length - 1));
      if (action === "confirm") openStore(STORES[storeIndex]);
      return;
    }
    if (inMods) {
      if (action === "confirm") useMods();
      return;
    }
    if (!game) return;
    if (action === "prevLetter") goToLetter(-1);
    if (action === "nextLetter") goToLetter(1);
    if (action === "left") setIndex(Math.max(selected - 1, 0));
    if (action === "right") setIndex(Math.min(selected + 1, games.length - 1));
    if (action === "confirm") openPage(game);
    if (action === "remove" && game.source === "Manual") confirmRemoval(game);
    if (action === "remove" && (game.source === "Steam" || game.source === "Epic") && game.installed) {
      confirmUninstall(game);
    }
    if (action === "favorite") toggleFavorite(game);
  }

  useController((action) => {
    expectChange(action);
    onAction(action);
  });

  // O som sai do que mudou na tela, não do botão: na ponta da estante nada anda e nada toca.
  const openScreens = [loggingIn, epicLoggingIn, store, browser.isOpen, backdrop.isOpen, overlay, userData.isOpen, settings.isOpen, page];
  const openCount = openScreens.filter(Boolean).length;
  const spot = [
    shelf,
    inStores ? storeIndex : selected,
    store?.id,
    page && [page.id, page.zone, page.button, page.item].join(),
    overlay && [overlay.title, overlay.index].join(),
    loggingIn,
    epicLoggingIn,
    settings.spot,
    userData.spot,
    browser.spot,
    backdrop.spot,
  ].join("/");
  const before = useRef({ spot, openCount });
  useEffect(() => {
    if (before.current.spot === spot) return;
    const closed = openCount < before.current.openCount;
    before.current = { spot, openCount };
    screenChanged(closed);
  }, [spot, openCount]);

  return (
    <main className="screen" onPointerDownCapture={() => expectChange("confirm")}>
      {backdrop.layer}
      <header>
        <nav aria-label="Estantes">
          {SHELVES.map((name) => (
            <span key={name} className={name === shelf ? "tab active" : "tab"}>
              {name}
            </span>
          ))}
        </nav>
      </header>
      {/* Fora do cabeçalho: continua visível por cima de qualquer tela. */}
      <div className="clock">
        <ConnectionIcons />
        <time>{clock}</time>
      </div>

      {inMods && <ModManager mods={mods} onConfirm={useMods} />}

      {!inMods && (
        <>
      <section className="details" aria-live="polite">
        {inStores ? (
          <>
            <h1>{STORES[storeIndex].name}</h1>
            <p>{STORES[storeIndex].about}</p>
          </>
        ) : game ? (
          <>
            <h1>{game.title}</h1>
            <p>
              {game.installed === false && !game.download && "Não instalado. "}
              {game.source === "Epic" && "Jogo da Epic Games"}
              {/* A Steam às vezes informa as horas sem a data: aí não dizemos "Nunca jogado". */}
              {game.source === "Epic"
                ? null
                : game.download
                ? downloadText(game.download)
                : game.lastPlayed === null && game.hours > 0
                ? `${game.hours} h no total`
                : lastPlayedText(game.lastPlayed) + (game.hours > 0 ? `, ${game.hours} h no total` : "")}
            </p>
            {game.download && (
              <>
                <progress max={100} value={percent(game.download)} aria-label="Download" />
                {!(game.appid !== undefined && live[game.appid]) && (
                  <p className="hint">A Steam atualiza este número de tempos em tempos.</p>
                )}
              </>
            )}
            {favorites.includes(game.id) && <p className="favorite">★ Favorito</p>}
          </>
        ) : library ? (
          <>
            <h1>{emptyText(shelf)[0]}</h1>
            <p>{emptyText(shelf)[1]}</p>
          </>
        ) : (
          <p>Lendo sua biblioteca…</p>
        )}
        {library?.warning && <p>{library.warning}</p>}
      </section>

      <ul
        className="shelf"
        // Mantém o jogo escolhido à vista deslizando a estante.
        style={{ "--offset": Math.max(selected - 3, 0) } as React.CSSProperties}
      >
        {inStores &&
          STORES.map((entry, i) => (
            <li
              key={entry.id}
              className={`case${i === storeIndex ? " open" : ""}${entry.logo ? " steam" : ""}${entry.image ? " branded" : ""}`}
              style={entry.logo ? undefined : { backgroundColor: entry.color }}
              aria-current={i === storeIndex}
              onClick={() => {
                setIndex(i);
                openStore(entry);
              }}
            >
              {entry.logo && (
                <svg className="store-logo" viewBox="0 0 24 24" aria-hidden="true">
                  <path d={entry.logo} />
                </svg>
              )}
              {entry.image && (
                <img src={i === storeIndex ? entry.image.full : entry.image.icon} alt={i === storeIndex ? entry.name : ""} />
              )}
              <span>{entry.name}</span>
            </li>
          ))}
        {games.map((g, i) => (
          <li
            key={g.id}
            className={`case${i === selected ? " open" : ""}${g.source === "Steam" ? " steam" : ""}${g.source === "Epic" ? " steam epic" : ""}`}
            // A capinha da Steam tem cor própria; as outras usam a cor do jogo.
            style={g.source === "Steam" || g.source === "Epic" ? undefined : { backgroundColor: g.color }}
            aria-current={i === selected}
          >
            {g.source === "Steam" && (
              <svg className="store-logo" viewBox="0 0 24 24" aria-label="Steam">
                <path d={siSteam.path} />
              </svg>
            )}
            {g.source === "Epic" && (
              <svg className="store-logo" viewBox="0 0 24 24" aria-label="Epic Games">
                <path d={siEpicgames.path} />
              </svg>
            )}
            <span>{g.title}</span>
            {g.download && <progress max={100} value={percent(g.download)} aria-hidden="true" />}
            {/* Nem todo jogo tem capa no servidor: se falhar, fica a cor com o nome. */}
            {i === selected && cover.source && (
              <img key={cover.source} src={cover.source} alt="" onError={cover.failed} />
            )}
          </li>
        ))}
      </ul>
        </>
      )}

      <footer>
        <span><kbd>A</kbd> {inStores ? "Entrar na loja" : "Abrir"}</span>
        {!inStores && !inMods && <span><kbd>Y</kbd> Favoritar</span>}
        {game?.source === "Manual" && <span><kbd>X</kbd> Remover</span>}
        {(game?.source === "Steam" || game?.source === "Epic") && game.installed && (
          <span><kbd>X</kbd> Desinstalar</span>
        )}
        <span><kbd>LB</kbd> <kbd>RB</kbd> Trocar estante</span>
        {!inStores && !inMods && <span><kbd>LT</kbd> <kbd>RT</kbd> Pular letra</span>}
        <span><kbd>Start</kbd> Menu</span>
      </footer>

      {letter && <div className="letter" aria-live="polite">{letter}</div>}

      {notice && <div className="notice" role="status">{notice}</div>}

      {page && pageGame && (
        <GamePage
          game={pageGame}
          cover={cover.source}
          onCoverError={cover.failed}
          facts={facts(pageGame)}
          progress={pageGame.download ? percent(pageGame.download) : undefined}
          favorite={favorites.includes(pageGame.id)}
          buttons={pageButtons(pageGame)}
          focus={{ ...page, button: Math.min(page.button, pageButtons(pageGame).length - 1) }}
          onFocus={(focus) => setPage({ ...focus, id: page.id })}
          achievements={achievements}
        />
      )}

      {settings.view}
      {userData.view}
      {browser.view}
      {backdrop.view}

      {loggingIn && <SteamLogin />}
      {epicLoggingIn && <EpicLogin />}
      {store && <StoreScreen store={store} />}

      {overlay && (
        <div className="overlay" role="menu">
          {overlay.title && <p>{overlay.title}</p>}
          {overlay.options.map((option, i) => (
            <button
              key={option.label}
              role="menuitem"
              className={i === overlay.index ? "focused" : ""}
              onClick={() => choose(i)}
            >
              {option.label}
            </button>
          ))}
        </div>
      )}
    </main>
  );
}
