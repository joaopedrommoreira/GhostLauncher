import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { Overlay } from "./Overlay";
import { StoreKeyboard } from "./StoreKeyboard";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import "@fontsource-variable/bricolage-grotesque";
import "@fontsource/atkinson-hyperlegible";

// A mesma página serve as janelas da sobreposição e do teclado das lojas.
const label = isTauri() ? getCurrentWindow().label : location.hash.slice(1);

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    {label === "overlay" ? <Overlay /> : label === "keyboard" ? <StoreKeyboard /> : <App />}
  </React.StrictMode>,
);
