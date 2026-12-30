import { useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

const CONTROLS = [
  ["Analógico esquerdo", "Mover o mouse"],
  ["Analógico direito", "Rolar"],
  ["A", "Clicar"],
  ["B", "Botão direito"],
  ["RB", "Teclado na tela, para entrar na sua conta"],
  ["LB", "Alt+Tab, entre o Vortex e o navegador"],
  ["Start", "Voltar ao launcher"],
];

/** A aba dos mods: instala o Vortex (da Nexus Mods) e depois o abre. */
export function useModManager(active: boolean, notify: (text: string) => void) {
  const [state, setState] = useState({ installed: false, installing: false });
  const [progress, setProgress] = useState("");

  const load = () => invoke<typeof state>("mods_state").then(setState);

  useEffect(() => {
    if (!active || !isTauri()) return;
    void load().catch((error) => notify(String(error)));
  }, [active]);

  useEffect(() => {
    if (!isTauri()) return;
    const stop = listen<string>("mods-progress", (event) => setProgress(event.payload));
    return () => void stop.then((off) => off());
  }, []);

  function install() {
    if (!isTauri()) return notify("Os mods só funcionam dentro do app.");
    setState({ installed: false, installing: true });
    setProgress("Começando…");
    void invoke("mods_install")
      .then(() => notify("Vortex instalado."))
      .catch((error) => notify(String(error)))
      .finally(() => {
        setProgress("");
        void load();
      });
  }

  function open() {
    void invoke("mods_open").catch((error) => notify(String(error)));
  }

  return { ...state, progress, install, open };
}

export function ModManager({
  mods,
  onConfirm,
}: {
  mods: ReturnType<typeof useModManager>;
  onConfirm: () => void;
}) {
  const label = mods.installing ? "Instalando…" : mods.installed ? "Abrir o Nexus Mods" : "Instalar o Vortex";
  return (
    <section className="mods" aria-live="polite">
      <h1>Mod Manager</h1>
      <p>
        {mods.installed
          ? "O Vortex, da Nexus Mods, abre por cima do launcher. Nele você entra na conta, escolhe o jogo e instala os mods."
          : "Para instalar mods é preciso o Vortex, o gerenciador oficial da Nexus Mods (cerca de 370 MB)."}
      </p>
      <button className="focused" onClick={onConfirm} disabled={mods.installing}>
        {label}
      </button>
      {mods.installing && <p role="status">{mods.progress}</p>}
      {mods.installed && (
        <dl>
          {CONTROLS.map(([button, does]) => (
            <div key={button}>
              <dt>
                <kbd>{button}</kbd>
              </dt>
              <dd>{does}</dd>
            </div>
          ))}
        </dl>
      )}
    </section>
  );
}
