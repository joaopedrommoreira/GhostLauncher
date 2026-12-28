/** Fica atrás da janela da Epic; o teclado abre por cima com RB. */
export function EpicLogin() {
  return (
    <div className="login" role="dialog" aria-label="Entrar na Epic Games">
      <h2>Entrar na Epic Games</h2>
      <p>
        <kbd>A</kbd> Clicar <kbd>RB</kbd> Teclado <kbd>Start</kbd> Cancelar
      </p>
    </div>
  );
}

/** Fica atrás da janela da Steam enquanto a pessoa entra na conta. */
export function SteamLogin() {
  return (
    <div className="login" role="dialog" aria-label="Entrar na Steam">
      <h2>Entrar na Steam</h2>
      <p>
        Com o app Steam do celular, leia o QR Code da página e confirme. <kbd>A</kbd> Clicar <kbd>B</kbd> Cancelar
      </p>
    </div>
  );
}
