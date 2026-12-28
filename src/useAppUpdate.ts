import { useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";

type Version = { current: string; available: string | null };

const EVERY = 6 * 60 * 60 * 1000;

/** A versão do launcher e, quando sai um release novo, qual é. */
export function useAppUpdate(notify: (text: string) => void) {
  const [version, setVersion] = useState<Version | null>(null);

  const check = () => invoke<Version>("app_update_check").then(setVersion);

  useEffect(() => {
    if (!isTauri()) return;
    // Sem internet não é problema: tenta de novo mais tarde.
    void check().catch(() => {});
    const timer = setInterval(() => void check().catch(() => {}), EVERY);
    return () => clearInterval(timer);
  }, []);

  function install() {
    notify("Baixando a atualização… o launcher reabre sozinho.");
    void invoke("app_update_install").catch((error) => notify(String(error)));
  }

  return { version, install, check: () => check().catch((error) => notify(String(error))) };
}
