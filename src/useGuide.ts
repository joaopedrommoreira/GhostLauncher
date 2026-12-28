import { useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import type { SettingsSection } from "./Settings";

type State = { enabled: boolean; steam_off: boolean; steam_running: boolean };

/** A seção das configurações sobre o botão Guia. */
export function useGuide(open: boolean, notify: (text: string) => void): SettingsSection {
  const [state, setState] = useState<State | null>(null);
  const [busy, setBusy] = useState(false);

  const load = () =>
    invoke<State>("guide_state")
      .then(setState)
      .catch((reason) => notify(String(reason)));

  useEffect(() => {
    if (open && isTauri()) void load();
  }, [open]);

  function change(command: string, args: Record<string, unknown>, done: string) {
    if (busy) return;
    setBusy(true);
    notify("Um instante…");
    invoke(command, args)
      .then(() => notify(done))
      .catch((reason) => notify(String(reason)))
      .then(load)
      .finally(() => setBusy(false));
  }

  const restart = (text: string, run: () => void) =>
    state?.steam_running ? { text, yes: "Reiniciar a Steam", run } : undefined;
  const steamOff = () => change("set_steam_overlay", { off: true }, "Sobreposição da Steam desativada.");
  const steamOn = () => change("set_steam_overlay", { off: false }, "Sobreposição da Steam ativada.");

  return {
    title: "Sobreposição",
    heading: "Botão Guia",
    note: !isTauri()
      ? "Disponível só dentro do app."
      : "Com um jogo aberto, o Guia mostra o tempo da sessão, print, sair do jogo e desligar.",
    items: state
      ? [
          {
            id: "guia-ligado",
            label: "Ligado",
            checked: state.enabled,
            run: () => change("set_guide_enabled", { enabled: true }, "Botão Guia ligado."),
          },
          {
            id: "guia-desligado",
            label: "Desligado",
            checked: !state.enabled,
            run: () => change("set_guide_enabled", { enabled: false }, "Botão Guia desligado."),
          },
          {
            id: "steam-desativada",
            heading: "Sobreposição da Steam",
            label: "Desativada",
            checked: state.steam_off,
            run: steamOff,
            confirm: state.steam_off
              ? undefined
              : restart("Para desativar, a Steam precisa fechar e abrir de novo. Fazer agora?", steamOff),
          },
          {
            id: "steam-ativada",
            label: "Ativada",
            checked: !state.steam_off,
            run: steamOn,
            confirm: state.steam_off
              ? restart("Para ativar, a Steam precisa fechar e abrir de novo. Fazer agora?", steamOn)
              : undefined,
          },
        ]
      : [],
  };
}
