import { useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import type { SettingsItem } from "./Settings";

type Network = { name: string; bars: number; open: boolean; connected: boolean };

const signal = (bars: number) => (bars >= 4 ? "Sinal ótimo" : bars === 3 ? "Sinal bom" : "Sinal fraco");

/** O submenu Redes. */
export function useWifi(open: boolean, notify: (text: string) => void) {
  const [networks, setNetworks] = useState<Network[] | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState("");
  /** A rede que está esperando a senha. */
  const [asking, setAsking] = useState<string | null>(null);

  function scan() {
    setError("");
    invoke<Network[]>("wifi_scan")
      .then(setNetworks)
      .catch((reason) => setError(String(reason)));
  }

  useEffect(() => {
    if (open && isTauri()) scan();
    if (!open) setAsking(null);
  }, [open]);

  function connect(name: string, password: string | null) {
    if (busy) return;
    setAsking(null);
    setBusy(name);
    invoke<"connected" | "password">("wifi_connect", { name, password })
      .then((outcome) => {
        if (outcome === "password") return setAsking(name);
        notify(`Conectado em ${name}.`);
        scan();
      })
      .catch((reason) => notify(String(reason)))
      .finally(() => setBusy(""));
  }

  const settingsPage = (page: string) => () => {
    notify("Abrindo o Windows… O analógico move o mouse e Start volta para cá.");
    void invoke("open_windows_settings", { page }).catch((reason) => notify(String(reason)));
  };

  const note = !isTauri()
    ? "As redes aparecem só dentro do app."
    : error
      ? error
      : busy
        ? `Conectando em ${busy}…`
        : networks === null
          ? "Procurando redes…"
          : networks.length === 0
            ? "Nenhuma rede ao alcance."
            : "Escolha uma rede para conectar.";

  const items: SettingsItem[] = (error ? [] : (networks ?? [])).map((network) => ({
    id: `rede-${network.name}`,
    label: network.name,
    value: `${signal(network.bars)}${network.open ? ", aberta" : ""}`,
    checked: network.connected,
    run: () => {
      if (!network.connected) connect(network.name, null);
    },
  }));
  items.push({ id: "procurar-redes", label: "Procurar de novo", run: scan });
  if (error.includes("Localização")) {
    items.push({ id: "localizacao", label: "Abrir a Localização do Windows", run: settingsPage("localizacao") });
  }
  items.push({ id: "wifi-windows", label: "Abrir o Wi-Fi do Windows", run: settingsPage("wifi") });

  return {
    note,
    items,
    asking,
    submit: (password: string) => asking && password && connect(asking, password),
    cancel: () => setAsking(null),
  };
}
