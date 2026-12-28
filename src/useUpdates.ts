import { useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import type { SettingsItem } from "./Settings";

type Found = { updates: { id: string; title: string; size: number }[]; reboot: boolean };

type Status = {
  state: "running" | "done" | "error";
  current: number;
  total: number;
  title: string;
  phase: string;
  failed: string[];
  reboot: boolean;
  message: string;
};

const sizeText = (bytes: number) =>
  bytes >= 1024 ** 3
    ? `${(bytes / 1024 ** 3).toLocaleString("pt-BR", { maximumFractionDigits: 1 })} GB`
    : `${Math.max(1, Math.round(bytes / 1024 ** 2))} MB`;

const failedText = (failed: string[]) =>
  failed.length === 0 ? "" : ` Não instalou: ${failed.join(", ")}.`;

/** O submenu de atualização do sistema. */
export function useUpdates(open: boolean, notify: (text: string) => void) {
  const [found, setFound] = useState<Found | null>(null);
  const [checking, setChecking] = useState(false);
  const [error, setError] = useState("");
  /** O andamento da instalação; null = nenhuma desde que o launcher abriu. */
  const [status, setStatus] = useState<Status | null>(null);
  const [asking, setAsking] = useState(false);
  const installing = status?.state === "running";

  function check() {
    if (checking || installing) return;
    setChecking(true);
    setError("");
    setStatus(null);
    invoke<Found>("check_updates")
      .then(setFound)
      .catch((reason) => setError(String(reason)))
      .finally(() => setChecking(false));
  }

  // Procura na primeira vez que o submenu abre.
  useEffect(() => {
    if (open && isTauri() && !found && !status) check();
  }, [open]);

  // Acompanha mesmo com a tela fechada, para avisar quando terminar.
  useEffect(() => {
    if (!installing) return;
    const timer = setInterval(() => {
      invoke<Status>("update_status")
        .then((next) => {
          setStatus(next);
          if (next.state === "running") return;
          setFound(null);
          notify(next.state === "done" ? "Atualização do Windows terminada." : "A atualização do Windows falhou.");
        })
        .catch((reason) => setError(String(reason)));
    }, 2000);
    return () => clearInterval(timer);
  }, [installing]);

  function install() {
    if (!found || asking) return;
    const ids = found.updates.map((u) => u.id);
    setAsking(true);
    setError("");
    notify("O Windows vai pedir permissão de administrador.");
    invoke("install_updates", { ids })
      .then(() =>
        setStatus({
          state: "running",
          current: 0,
          total: ids.length,
          title: "",
          phase: "Preparando",
          failed: [],
          reboot: false,
          message: "",
        }),
      )
      .catch((reason) => setError(String(reason)))
      .finally(() => setAsking(false));
  }

  const reboot = status?.reboot || found?.reboot;
  const count = found?.updates.length ?? 0;

  let note: string;
  if (!isTauri()) note = "As atualizações aparecem só dentro do app.";
  else if (error) note = error;
  else if (status?.state === "running")
    note =
      status.current === 0
        ? "Preparando a instalação… Pode continuar usando o launcher."
        : `${status.phase} ${status.current} de ${status.total}: ${status.title}`;
  else if (status?.state === "error") note = `A instalação falhou. ${status.message}`;
  else if (status?.state === "done")
    note = `Terminado.${failedText(status.failed)}${status.reboot ? " Reinicie o PC para concluir." : ""}`;
  else if (checking) note = "Procurando atualizações… Isso pode levar um minuto.";
  else if (!found) note = "Escolha Procurar atualizações.";
  else if (count > 0) note = count === 1 ? "1 atualização pendente." : `${count} atualizações pendentes.`;
  else note = found.reboot ? "Reinicie o PC para concluir as atualizações." : "O Windows está em dia.";

  const items: SettingsItem[] = [];
  if (!installing) {
    if (!status && found && count > 0) {
      items.push({
        id: "instalar",
        label: asking ? "Aguardando a permissão…" : "Instalar tudo",
        value: sizeText(found.updates.reduce((sum, u) => sum + u.size, 0)),
        run: install,
      });
    }
    if (reboot) {
      items.push({
        id: "reiniciar",
        label: "Reiniciar o PC",
        run: () => {},
        confirm: {
          text: "Reiniciar o PC agora? O que não estiver salvo será perdido.",
          yes: "Reiniciar",
          run: () => void invoke("reboot_pc").catch((reason) => notify(String(reason))),
        },
      });
    }
    items.push({ id: "procurar", label: "Procurar atualizações", run: check });
  }
  items.push({
    id: "windows-update",
    label: "Abrir o Windows Update",
    run: () => {
      notify("Abrindo o Windows Update… O analógico move o mouse e Start volta para cá.");
      void invoke("open_windows_update").catch((reason) => notify(String(reason)));
    },
  });

  const list = !status && found ? found.updates.map((u) => `${u.title} (${sizeText(u.size)})`) : [];

  return { note, items, list };
}
