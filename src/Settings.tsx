import { Fragment, useEffect, useRef, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import type { Action } from "./useController";
import { play } from "./sound";
import { useVideo } from "./useVideo";
import { useUpdates } from "./useUpdates";
import { useWifi } from "./useWifi";
import { useBluetooth } from "./useBluetooth";
import { useKeyboard } from "./Keyboard";
import { useGuide } from "./useGuide";
import type { useAppUpdate } from "./useAppUpdate";

export type SettingsItem = {
  id: string;
  label: string;
  /** Marca a opção em uso, numa lista de escolha. */
  checked?: boolean;
  /** Começa um grupo novo, com este título. */
  heading?: string;
  /** O valor atual, à direita. */
  value?: string;
  /** Faz parte da lista aberta por outra linha. */
  option?: boolean;
  /** Para onde o destaque volta depois desta escolha (a lista se fecha). */
  returnTo?: string;
  run: () => void;
  /** Pergunta antes de fazer algo sem volta. */
  confirm?: { text: string; yes: string; run: () => void };
  /** Abre um submenu em vez de rodar. */
  opens?: string;
};

export type SettingsSection = {
  title: string;
  heading: string;
  note: string;
  items: SettingsItem[];
  /** Linhas só de leitura, abaixo das opções. */
  details?: string[];
  /** Submenus, pelo id que a opção `opens` usa. */
  pages?: Record<string, Page>;
  /** O que os botões do controle fazem fora do launcher. */
  controls?: { title: string; list: { button: string; does: string }[] };
};

type Page = Pick<SettingsSection, "heading" | "note" | "items" | "details">;

type Device = { id: string; name: string; current: boolean };

/** A seção Sistema: relê as saídas enquanto a tela está aberta, porque elas ligam e desligam. */
function useAudioSection(open: boolean, notify: (text: string) => void): SettingsSection {
  const [devices, setDevices] = useState<Device[] | null>(null);
  const [error, setError] = useState("");

  const load = () =>
    invoke<Device[]>("audio_devices")
      .then((found) => {
        setDevices(found);
        setError("");
      })
      .catch((reason) => setError(String(reason)));

  useEffect(() => {
    if (!open || !isTauri()) return;
    void load();
    const timer = setInterval(() => void load(), 2000);
    return () => clearInterval(timer);
  }, [open]);

  const note = !isTauri()
    ? "A lista de saídas aparece só dentro do app."
    : error ||
      (devices === null
        ? "Procurando as saídas de áudio…"
        : devices.length === 0
          ? "Nenhuma saída de áudio ligada."
          : "Só aparecem as saídas ligadas agora. Se a da TV sumiu, ligue a TV e ela volta para a lista.");

  return {
    title: "Sistema",
    heading: "Saída de áudio",
    note,
    items: (devices ?? []).map((device) => ({
      id: device.id,
      label: device.name,
      checked: device.current,
      run: () =>
        void invoke("set_audio_device", { id: device.id })
          .then(() => notify(`Som saindo em ${device.name}.`))
          .catch((reason) => notify(String(reason)))
          .then(load),
    })),
  };
}

/** A linha "Iniciar com o Windows". */
function useStartup(open: boolean, notify: (text: string) => void): SettingsItem {
  const [state, setState] = useState<{ available: boolean; enabled: boolean } | null>(null);

  const load = () => invoke<{ available: boolean; enabled: boolean }>("startup_state").then(setState);

  useEffect(() => {
    if (open && isTauri()) void load().catch((reason) => notify(String(reason)));
  }, [open]);

  return {
    id: "inicio",
    label: "Iniciar com o Windows",
    value: !state ? "" : !state.available ? "Só na versão final" : state.enabled ? "Ligado" : "Desligado",
    run: () => {
      if (!state?.available) return;
      void invoke("set_startup", { enabled: !state.enabled })
        .then(load)
        .catch((reason) => notify(String(reason)));
    },
  };
}

/** Onde está o destaque: na lista de seções, nas opções da seção ou num submenu dela. */
type Focus = { section: number; item: number; inside: boolean; page?: string };

export function useSettings(
  others: SettingsSection[],
  notify: (text: string) => void,
  app: ReturnType<typeof useAppUpdate>,
) {
  const [focus, setFocus] = useState<Focus | null>(null);
  const audio = useAudioSection(focus !== null, notify);
  const video = useVideo(focus !== null, notify);
  const updates = useUpdates(focus?.page === "atualizacao", notify);
  const current = audio.items.find((i) => i.checked)?.label;
  const startup = useStartup(focus !== null, notify);
  const wifi = useWifi(focus?.page === "redes", notify);
  const bluetooth = useBluetooth(focus?.page === "bluetooth", notify);
  const keyboard = useKeyboard(wifi.submit, wifi.cancel);
  useEffect(() => keyboard.clear(), [wifi.asking]);
  const system: SettingsSection = {
    title: "Sistema",
    heading: "Sistema",
    note: "Ajustes do PC, sem sair do launcher.",
    items: [
      { id: "desktop", label: "Modo desktop", opens: "desktop", run: () => {} },
      { id: "som", label: "Som", value: current, opens: "som", run: () => {} },
      { id: "video", label: "Vídeo", value: video.items[0]?.value, opens: "video", run: () => {} },
      { id: "redes", label: "Redes", opens: "redes", run: () => {} },
      { id: "bluetooth", label: "Bluetooth", opens: "bluetooth", run: () => {} },
      { id: "atualizacao", label: "Atualização do sistema", opens: "atualizacao", run: () => {} },
      startup,
      {
        id: "versao",
        label: app.version?.available ? "Atualizar o GhostLauncher" : "Versão do GhostLauncher",
        value: app.version?.available ?? app.version?.current ?? "",
        run: () => (app.version?.available ? app.install() : void app.check()),
      },
    ],
    pages: {
      desktop: {
        heading: "Modo desktop",
        note: "O launcher é minimizado e o controle vira mouse no Windows.",
        items: [
          {
            id: "entrar-desktop",
            label: "Entrar no modo desktop",
            run: () => void invoke("desktop_mode").catch((reason) => notify(String(reason))),
          },
        ],
        details: [
          "Analógico esquerdo: mover o mouse. Direito: rolar.",
          "A: clicar (segure para arrastar). X: dois cliques.",
          "B: botão direito. Y: copiar.",
          "LB: Alt+Tab. Segure e use o direcional para escolher.",
          "RB: teclado na tela.",
          "Start: voltar ao launcher.",
        ],
      },
      som: { heading: "Som", note: audio.note, items: audio.items },
      video: { heading: "Vídeo", note: "A troca vale para a tela do launcher.", items: video.items },
      redes: { heading: "Redes", note: wifi.note, items: wifi.items },
      bluetooth: { heading: "Bluetooth", note: bluetooth.note, items: bluetooth.items },
      atualizacao: { heading: "Atualização do sistema", note: updates.note, items: updates.items, details: updates.list },
    },
  };
  const guide = useGuide(focus !== null, notify);
  const sections = [system, guide, ...others];
  const pageOf = (at: Focus): Page => (at.page && sections[at.section].pages?.[at.page]) || sections[at.section];

  /** Uma pergunta de sim ou não antes de algo sem volta. */
  const [asking, setAsking] = useState<NonNullable<SettingsItem["confirm"]> | null>(null);
  /** Na confirmação do vídeo, o destaque começa em voltar: seguro se a tela ficou ruim. */
  const [keeping, setKeeping] = useState(false);
  const confirming = video.seconds !== null;
  useEffect(() => setKeeping(false), [confirming]);
  const [agreeing, setAgreeing] = useState(false);

  /** Sai do submenu e volta para a linha que o abriu. */
  function leavePage(at: Focus) {
    const item = sections[at.section].items.findIndex((i) => i.opens === at.page);
    setFocus({ section: at.section, item: Math.max(item, 0), inside: true });
  }

  function choose(entry: SettingsItem) {
    if (entry.opens && focus) {
      play("select");
      return setFocus({ section: focus.section, item: 0, inside: true, page: entry.opens });
    }
    if (entry.confirm) {
      play("select");
      setAgreeing(false);
      return setAsking(entry.confirm);
    }
    entry.run();
    // Nem toda opção muda a tela, mas toda escolha tem som.
    play("select");
    if (entry.returnTo && focus) {
      const back = pageOf(focus).items.findIndex((i) => i.id === entry.returnTo);
      setFocus({ ...focus, item: back, inside: true });
    }
  }

  const highlighted = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    highlighted.current?.scrollIntoView({ block: "nearest" });
  }, [focus?.section, focus?.item, focus?.inside, focus?.page]);

  function handle(action: Action) {
    if (!focus) return;
    if (confirming) {
      if (action === "up" || action === "down" || action === "left" || action === "right") setKeeping(!keeping);
      if (action === "confirm") video.answer(keeping);
      if (action === "back" || action === "menu") video.answer(false);
      return;
    }
    // O teclado da senha do Wi-Fi fica com todos os botões.
    if (wifi.asking) return keyboard.handle(action);
    if (asking) {
      if (action === "up" || action === "down" || action === "left" || action === "right") setAgreeing(!agreeing);
      if (action === "confirm") {
        if (agreeing) asking.run();
        setAsking(null);
      }
      if (action === "back" || action === "menu") setAsking(null);
      return;
    }
    const { items } = pageOf(focus);
    // A lista pode ter encolhido (um aparelho desligado, por exemplo).
    const item = Math.min(focus.item, Math.max(items.length - 1, 0));
    const inside = focus.inside && items.length > 0;
    const goTo = (section: number) =>
      setFocus({ section: Math.min(Math.max(section, 0), sections.length - 1), item: 0, inside: false });

    if (action === "menu") return setFocus(null);
    if (focus.page && (action === "back" || action === "left")) return leavePage(focus);
    if (action === "back") return inside ? setFocus({ ...focus, inside: false }) : setFocus(null);
    if (action === "prevShelf") return goTo(focus.section - 1);
    if (action === "nextShelf") return goTo(focus.section + 1);
    if (inside) {
      if (action === "up") setFocus({ ...focus, item: Math.max(item - 1, 0) });
      if (action === "down") setFocus({ ...focus, item: Math.min(item + 1, items.length - 1) });
      if (action === "left") setFocus({ ...focus, inside: false });
      if (action === "confirm") choose(items[item]);
    } else {
      if (action === "up") goTo(focus.section - 1);
      if (action === "down") goTo(focus.section + 1);
      if ((action === "right" || action === "confirm") && items.length > 0) {
        setFocus({ ...focus, item: 0, inside: true });
      }
    }
  }

  let view = null;
  if (focus) {
    const section = sections[focus.section];
    const shown = pageOf(focus);
    const item = Math.min(focus.item, shown.items.length - 1);
    view = (
      <div className="settings" role="dialog" aria-label="Configurações">
        <h1>Configurações</h1>
        <nav aria-label="Seções">
          {sections.map((entry, i) => (
            <button
              key={entry.title}
              className={i !== focus.section ? "" : focus.inside ? "active" : "active focused"}
              onClick={() => setFocus({ section: i, item: 0, inside: false })}
            >
              {entry.title}
            </button>
          ))}
        </nav>
        <section>
          <h2>{shown.heading}</h2>
          <p>{shown.note}</p>
          {shown.items.map((entry, i) => (
            <Fragment key={entry.id}>
              {entry.heading && <h2>{entry.heading}</h2>}
              <button
                ref={focus.inside && i === item ? highlighted : undefined}
                className={`${entry.option ? "option " : ""}${focus.inside && i === item ? "focused" : ""}`}
                aria-pressed={entry.checked}
                onClick={() => {
                  setFocus({ ...focus, item: i, inside: true });
                  choose(entry);
                }}
              >
                <span>{entry.label}</span>
                {entry.value && <span>{entry.value}</span>}
                {entry.checked && <span>Em uso</span>}
              </button>
            </Fragment>
          ))}
          {shown.details && shown.details.length > 0 && (
            <ul className="details-list">
              {shown.details.map((line) => (
                <li key={line}>{line}</li>
              ))}
            </ul>
          )}
          {section.controls && (
            <div className="controls">
              <h3>{section.controls.title}</h3>
              <ul>
                {section.controls.list.map(({ button, does }) => (
                  <li key={button}>
                    <kbd>{button}</kbd> {does}
                  </li>
                ))}
              </ul>
            </div>
          )}
        </section>
        {confirming && (
          <div className="overlay" role="alertdialog">
            <p>Manter este modo de vídeo? Sem confirmação, volta ao anterior em {video.seconds} s.</p>
            <button className={keeping ? "" : "focused"} onClick={() => video.answer(false)}>
              Voltar ao anterior
            </button>
            <button className={keeping ? "focused" : ""} onClick={() => video.answer(true)}>
              Manter
            </button>
          </div>
        )}
        {wifi.asking && (
          <div className="userdata" role="dialog" aria-label="Senha do Wi-Fi">
            <h2>Senha de {wifi.asking}</h2>
            {keyboard.view}
            <footer>
              <span><kbd>A</kbd> Digitar</span>
              <span><kbd>X</kbd> Apagar</span>
              <span><kbd>Y</kbd> Mostrar</span>
              <span><kbd>Start</kbd> Conectar</span>
              <span><kbd>B</kbd> Cancelar</span>
            </footer>
          </div>
        )}
        {asking && (
          <div className="overlay" role="alertdialog">
            <p>{asking.text}</p>
            <button className={agreeing ? "" : "focused"} onClick={() => setAsking(null)}>
              Cancelar
            </button>
            <button
              className={agreeing ? "focused" : ""}
              onClick={() => {
                asking.run();
                setAsking(null);
              }}
            >
              {asking.yes}
            </button>
          </div>
        )}
        <footer>
          <span><kbd>A</kbd> Escolher</span>
          <span><kbd>B</kbd> {focus.page ? "Voltar" : focus.inside ? "Voltar às seções" : "Fechar"}</span>
          <span><kbd>LB</kbd> <kbd>RB</kbd> Trocar de seção</span>
        </footer>
      </div>
    );
  }

  return {
    isOpen: focus !== null,
    /** Onde está o destaque; muda quando ele anda (para os sons). */
    spot: focus ? [focus.section, focus.item, focus.inside, focus.page, confirming, keeping, asking?.text, agreeing, wifi.asking, wifi.asking && keyboard.spot].join("|") : "",
    open: () => setFocus({ section: 0, item: 0, inside: false }),
    handle,
    view,
  };
}
