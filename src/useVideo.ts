import { useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import type { SettingsItem } from "./Settings";

/** O mesmo prazo do Rust, que desfaz a troca sozinho. */
const CONFIRM_SECONDS = 15;

type Modes = {
  current: { width: number; height: number; rate: number };
  resolutions: { width: number; height: number; rates: number[] }[];
};

const size = (width: number, height: number) => `${width} × ${height}`;

/** As opções de vídeo da seção Sistema e a confirmação depois de uma troca. */
export function useVideo(open: boolean, notify: (text: string) => void) {
  const [modes, setModes] = useState<Modes | null>(null);
  const [expanded, setExpanded] = useState<"resolution" | "rate" | null>(null);
  /** Segundos que faltam para confirmar; null = nada pendente. */
  const [seconds, setSeconds] = useState<number | null>(null);

  const load = () =>
    invoke<Modes>("video_modes")
      .then(setModes)
      .catch((reason) => notify(String(reason)));

  useEffect(() => {
    if (!open) return setExpanded(null);
    if (isTauri()) void load();
  }, [open]);

  useEffect(() => {
    if (seconds === null) return;
    if (seconds === 0) {
      setSeconds(null);
      notify("Sem confirmação: voltei ao modo anterior.");
      // Dá tempo de o Rust desfazer antes de reler.
      setTimeout(() => void load(), 1500);
      return;
    }
    const timer = setTimeout(() => setSeconds(seconds - 1), 1000);
    return () => clearTimeout(timer);
  }, [seconds]);

  function apply(width: number, height: number, rate: number) {
    setExpanded(null);
    const now = modes!.current;
    if (now.width === width && now.height === height && now.rate === rate) return;
    invoke("set_video_mode", { width, height, rate })
      .then(() => {
        setSeconds(CONFIRM_SECONDS);
        return load();
      })
      .catch((reason) => notify(String(reason)));
  }

  function answer(keep: boolean) {
    setSeconds(null);
    invoke(keep ? "keep_video_mode" : "revert_video_mode")
      .catch((reason) => notify(String(reason)))
      .then(load);
  }

  const items: SettingsItem[] = [];
  if (modes) {
    const { current, resolutions } = modes;
    const rates = resolutions.find((r) => r.width === current.width && r.height === current.height)?.rates ?? [];
    const toggle = (name: "resolution" | "rate") => () => setExpanded(expanded === name ? null : name);

    items.push({
      id: "resolucao",
      label: "Resolução",
      value: size(current.width, current.height),
      run: toggle("resolution"),
    });
    if (expanded === "resolution") {
      for (const r of resolutions) {
        items.push({
          id: `resolucao-${r.width}x${r.height}`,
          label: size(r.width, r.height),
          checked: r.width === current.width && r.height === current.height,
          option: true,
          returnTo: "resolucao",
          run: () => apply(r.width, r.height, r.rates.includes(current.rate) ? current.rate : r.rates[0]),
        });
      }
    }
    items.push({ id: "taxa", label: "Taxa de atualização", value: `${current.rate} Hz`, run: toggle("rate") });
    if (expanded === "rate") {
      for (const rate of rates) {
        items.push({
          id: `taxa-${rate}`,
          label: `${rate} Hz`,
          checked: rate === current.rate,
          option: true,
          returnTo: "taxa",
          run: () => apply(current.width, current.height, rate),
        });
      }
    }
  }

  return { items, seconds, answer };
}
