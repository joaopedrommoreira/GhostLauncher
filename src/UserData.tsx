import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useKeyboard } from "./Keyboard";
import type { Action } from "./useController";

const MIN_PASSWORD = 8;

type Drive = { root: string; label: string; kind: string; free: number | null; system: boolean };
type Backup = { path: string; name: string; place: string };

type Step =
  | { name: "destination" }
  | { name: "new-password"; drive: string; first?: string }
  | { name: "source" }
  | { name: "password"; path: string }
  | { name: "replace"; path: string; password: string | null }
  | { name: "working"; text: string }
  | { name: "done"; text: string; reload: boolean };

type Row = { id: string; label: string; detail: string; run: () => void };

const size = (bytes: number) =>
  `${(bytes / 1024 ** 3).toLocaleString("pt-BR", { maximumFractionDigits: 1 })} GB livres`;

function stamp() {
  const now = new Date();
  const two = (value: number) => String(value).padStart(2, "0");
  const day = `${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())}`;
  return `${day}-${two(now.getHours())}${two(now.getMinutes())}${two(now.getSeconds())}`;
}

/** As telas de "Exportar dados" e "Importar dados". */
export function useUserData(notify: (text: string) => void) {
  const [step, setStep] = useState<Step | null>(null);
  const [index, setIndex] = useState(0);
  const [drives, setDrives] = useState<Drive[] | null>(null);
  const [backups, setBackups] = useState<Backup[] | null>(null);

  const keyboard = useKeyboard(typed, () => go(step?.name === "password" ? { name: "source" } : { name: "destination" }));

  function go(next: Step | null) {
    setIndex(0);
    keyboard.clear();
    setStep(next);
  }

  // Pendrives entram e saem: relê enquanto a lista está na tela.
  const listing = step?.name === "destination" || step?.name === "source" ? step.name : null;
  useEffect(() => {
    if (!listing) return;
    let stopped = false;
    const load = () => {
      const request =
        listing === "destination"
          ? invoke<Drive[]>("list_drives").then((found) => !stopped && setDrives(found))
          : invoke<Backup[]>("find_backups").then((found) => !stopped && setBackups(found));
      request.catch((error) => notify(String(error)));
    };
    setDrives(null);
    setBackups(null);
    load();
    const timer = setInterval(load, 2000);
    return () => {
      stopped = true;
      clearInterval(timer);
    };
  }, [listing]);

  function exportTo(drive: string, password: string | null) {
    go({ name: "working", text: "Exportando… não tire o dispositivo." });
    invoke<string>("export_data", { drive, stamp: stamp(), password })
      .then((file) => go({ name: "done", text: `Backup salvo em ${file}`, reload: false }))
      .catch((error) => go({ name: "done", text: String(error), reload: false }));
  }

  function importFrom(path: string, password: string | null) {
    go({ name: "working", text: "Importando…" });
    invoke("import_data", { path, password })
      .then(() => go({ name: "done", text: "Dados importados. Aperte A para recarregar o launcher.", reload: true }))
      .catch((error) => {
        notify(String(error));
        go(String(error) === "Senha errada" ? { name: "password", path } : { name: "source" });
      });
  }

  function typed(text: string) {
    if (step?.name === "password") return go({ name: "replace", path: step.path, password: text });
    if (step?.name !== "new-password") return;
    if (text.length < MIN_PASSWORD) return notify(`Use pelo menos ${MIN_PASSWORD} caracteres.`);
    if (step.first === undefined) return go({ ...step, first: text });
    if (text === step.first) return exportTo(step.drive, text);
    notify("As senhas não são iguais. Digite de novo.");
    go({ name: "new-password", drive: step.drive });
  }

  let title = "";
  let note = "";
  let rows: Row[] = [];
  if (step?.name === "destination") {
    title = "Exportar para onde?";
    note = drives === null ? "Procurando armazenamentos…" : "Conecte o pendrive e ele aparece aqui.";
    rows = (drives ?? []).map((drive) => ({
      id: drive.root,
      label: drive.system
        ? `Este PC (${drive.root}), na pasta Downloads`
        : `${drive.label || drive.kind} (${drive.root})`,
      detail: `${drive.kind}${drive.free === null ? ", sem disco gravável" : `, ${size(drive.free)}`}`,
      run: () =>
        void invoke<boolean>("backup_has_secrets")
          .then((secrets) =>
            secrets ? go({ name: "new-password", drive: drive.root }) : exportTo(drive.root, null),
          )
          .catch((error) => notify(String(error))),
    }));
  } else if (step?.name === "source") {
    title = "Importar qual backup?";
    note =
      backups === null
        ? "Procurando backups…"
        : backups.length === 0
          ? "Nenhum backup encontrado. Conecte o pendrive; o arquivo precisa estar na raiz dele ou em Downloads."
          : "Procuro na raiz de cada dispositivo e na pasta Downloads.";
    rows = (backups ?? []).map((backup) => ({
      id: backup.path,
      label: backup.name,
      detail: backup.place,
      run: () =>
        void invoke<boolean>("backup_needs_password", { path: backup.path })
          .then((needed) =>
            go(needed ? { name: "password", path: backup.path } : { name: "replace", path: backup.path, password: null }),
          )
          .catch((error) => notify(String(error))),
    }));
  } else if (step?.name === "replace") {
    title = "Substituir os dados atuais?";
    note = "Jogos adicionados, favoritos, capas, fundo e chave deste PC dão lugar aos do backup. O login da Steam não muda.";
    rows = [
      { id: "cancelar", label: "Cancelar", detail: "", run: () => go({ name: "source" }) },
      { id: "substituir", label: "Substituir", detail: "", run: () => importFrom(step.path, step.password) },
    ];
  } else if (step?.name === "new-password") {
    title = step.first === undefined ? "Crie a senha do backup" : "Digite a senha outra vez";
    note = `Ela protege a chave do SteamGridDB. Pelo menos ${MIN_PASSWORD} caracteres; sem ela não dá para importar.`;
  } else if (step?.name === "password") {
    title = "Senha do backup";
    note = "A senha que você criou ao exportar.";
  } else if (step) {
    title = step.text;
  }

  const typing = step?.name === "new-password" || step?.name === "password";
  const selected = Math.min(index, Math.max(rows.length - 1, 0));

  function close() {
    if (step?.name === "done" && step.reload) location.reload();
    else go(null);
  }

  function handle(action: Action) {
    if (!step || step.name === "working") return;
    if (step.name === "done") {
      if (action === "confirm" || action === "back" || action === "menu") close();
      return;
    }
    if (typing) return keyboard.handle(action);
    if (action === "up") setIndex(Math.max(selected - 1, 0));
    if (action === "down") setIndex(Math.min(selected + 1, rows.length - 1));
    if (action === "confirm") rows[selected]?.run();
    if (action === "back" || action === "menu") go(step.name === "replace" ? { name: "source" } : null);
  }

  const view = step && (
    <div className="userdata" role="dialog" aria-label={title}>
      <h2>{title}</h2>
      {note && <p>{note}</p>}
      {typing ? (
        keyboard.view
      ) : (
        <div className="choices">
          {rows.map((row, i) => (
            <button
              key={row.id}
              className={i === selected ? "focused" : ""}
              onClick={() => {
                setIndex(i);
                row.run();
              }}
            >
              <span>{row.label}</span>
              <span>{row.detail}</span>
            </button>
          ))}
          {step.name === "done" && (
            <button className="focused" onClick={close}>
              {step.reload ? "Recarregar" : "Voltar"}
            </button>
          )}
        </div>
      )}
      <footer>
        {typing ? (
          <>
            <span><kbd>A</kbd> Digitar</span>
            <span><kbd>X</kbd> Apagar</span>
            <span><kbd>Y</kbd> Mostrar</span>
            <span><kbd>Start</kbd> Pronto</span>
            <span><kbd>B</kbd> Voltar</span>
          </>
        ) : (
          step.name !== "working" && (
            <>
              <span><kbd>A</kbd> Escolher</span>
              <span><kbd>B</kbd> Voltar</span>
            </>
          )
        )}
      </footer>
    </div>
  );

  return {
    isOpen: step !== null,
    /** Onde está o destaque; muda quando ele anda (para os sons). */
    spot: step ? [title, selected, keyboard.spot].join("|") : "",
    startExport: () => go({ name: "destination" }),
    startImport: () => go({ name: "source" }),
    handle,
    view,
  };
}
