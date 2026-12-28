import { useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import type { SettingsItem } from "./Settings";

type Paired = { id: string; name: string; connected: boolean; classic: boolean };
type State = { on: boolean | null; devices: Paired[] };
type Nearby = { id: string; name: string };

/** O submenu Bluetooth. */
export function useBluetooth(open: boolean, notify: (text: string) => void) {
  const [state, setState] = useState<State | null>(null);
  const [error, setError] = useState("");
  const [nearby, setNearby] = useState<Nearby[] | null>(null);
  const [busy, setBusy] = useState("");
  /** O aparelho pareado cujas ações estão abertas. */
  const [expanded, setExpanded] = useState<string | null>(null);

  const load = () =>
    invoke<State>("bluetooth_state")
      .then((found) => {
        setState(found);
        setError("");
      })
      .catch((reason) => setError(String(reason)));

  useEffect(() => {
    if (!open) {
      setExpanded(null);
      setNearby(null);
      return;
    }
    if (!isTauri()) return;
    void load();
    const timer = setInterval(() => void load(), 4000);
    return () => clearInterval(timer);
  }, [open]);

  /** Um pedido de cada vez, com o aviso do que está acontecendo. */
  function act(doing: string, command: string, args: Record<string, unknown>, done: string, after?: () => void) {
    if (busy) return;
    setBusy(doing);
    invoke(command, args)
      .then(() => {
        notify(done);
        after?.();
      })
      .catch((reason) => notify(String(reason)))
      .then(load)
      .finally(() => setBusy(""));
  }

  function search() {
    if (busy) return;
    setBusy("Procurando aparelhos por 10 segundos…");
    setNearby(null);
    invoke<Nearby[]>("bluetooth_search")
      .then(setNearby)
      .catch((reason) => notify(String(reason)))
      .finally(() => setBusy(""));
  }

  const items: SettingsItem[] = [];
  const on = state?.on === true;

  if (state && state.on !== null) {
    items.push(
      on
        ? {
            id: "bt-energia",
            label: "Desligar o Bluetooth",
            run: () => {},
            confirm: {
              text: "Desligar o Bluetooth? Se o seu controle for Bluetooth, ele desconecta junto.",
              yes: "Desligar",
              run: () => act("Desligando…", "bluetooth_power", { on: false }, "Bluetooth desligado."),
            },
          }
        : {
            id: "bt-energia",
            label: "Ligar o Bluetooth",
            run: () => act("Ligando…", "bluetooth_power", { on: true }, "Bluetooth ligado."),
          },
    );
  }

  if (on) {
    state.devices.forEach((device, i) => {
      const row = `bt-${device.id}`;
      items.push({
        id: row,
        heading: i === 0 ? "Meus aparelhos" : undefined,
        label: device.name,
        value: device.connected ? "Conectado" : "Desconectado",
        run: () => setExpanded(expanded === device.id ? null : device.id),
      });
      if (expanded !== device.id) return;
      if (device.connected && device.classic) {
        items.push({
          id: `${row}-desconectar`,
          label: "Desconectar",
          option: true,
          returnTo: row,
          run: () => {
            setExpanded(null);
            act("Desconectando…", "bluetooth_disconnect", { id: device.id }, `${device.name} desconectado.`);
          },
        });
      }
      items.push({
        id: `${row}-remover`,
        label: "Remover deste PC",
        option: true,
        run: () => {},
        confirm: {
          text: `Remover ${device.name}? Para usar de novo, será preciso parear.`,
          yes: "Remover",
          run: () => {
            setExpanded(null);
            act("Removendo…", "bluetooth_remove", { id: device.id }, `${device.name} removido.`);
          },
        },
      });
    });

    items.push({ id: "bt-procurar", heading: "Novo aparelho", label: "Procurar aparelhos", run: search });
    for (const device of nearby ?? []) {
      items.push({
        id: `novo-${device.id}`,
        label: device.name,
        value: "Parear",
        run: () =>
          act(`Pareando com ${device.name}…`, "bluetooth_pair", { id: device.id }, `${device.name} pareado.`, () =>
            setNearby((list) => list?.filter((d) => d.id !== device.id) ?? null),
          ),
      });
    }
  }

  items.push({
    id: "bt-windows",
    label: "Abrir o Bluetooth do Windows",
    run: () => {
      notify("Abrindo o Windows… O analógico move o mouse e Start volta para cá.");
      void invoke("open_windows_settings", { page: "bluetooth" }).catch((reason) => notify(String(reason)));
    },
  });

  const note = !isTauri()
    ? "Os aparelhos aparecem só dentro do app."
    : error ||
      busy ||
      (state === null
        ? "Lendo o Bluetooth…"
        : state.on === null
          ? "Este PC não tem Bluetooth."
          : !on
            ? "Desligado."
            : nearby && nearby.length === 0
              ? "Nada novo por perto. Deixe o aparelho em modo de pareamento e procure de novo."
              : "Ligado.");

  return { note, items };
}
