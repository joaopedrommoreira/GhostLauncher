import { siSteam } from "simple-icons";
import nuuvemLogo from "./assets/nuuvem.png";
import nuuvemCloud from "./assets/nuuvem-nuvem.png";

/** `id` é o que o store.rs conhece; o endereço fica lá. */
export type Store = {
  id: string;
  name: string;
  about: string;
  color: string;
  /** Desenho de um ícone, para a capinha da Steam. */
  logo?: string;
  /** Logo em imagem: o ícone na lombada e a marca inteira na caixa aberta. */
  image?: { icon: string; full: string };
};

export const STORES: Store[] = [
  {
    id: "steam",
    name: "Steam",
    about: "O que você comprar entra direto na sua biblioteca.",
    color: "#0d1422",
    logo: siSteam.path,
  },
  {
    id: "nuuvem",
    name: "Nuuvem",
    about: "Loja brasileira de jogos digitais.",
    color: "#1f5fe0",
    image: { icon: nuuvemCloud, full: nuuvemLogo },
  },
];

/** Não é uma loja: a página da chave das capas, aberta na mesma janela. */
export const SGDB_PAGE: Store = { id: "sgdb", name: "SteamGridDB", about: "", color: "" };

/** Fica por baixo da janela da loja; só o rodapé aparece. */
export function StoreScreen({ store }: { store: Store }) {
  return (
    <div className="store" role="dialog" aria-label={store.name}>
      <p>Abrindo {store.name}…</p>
      <footer>
        <span><kbd>A</kbd> Clicar</span>
        <span><kbd>B</kbd> Botão direito</span>
        <span><kbd>X</kbd> Dois cliques</span>
        <span><kbd>Y</kbd> Copiar</span>
        <span><kbd>LB</kbd> Página anterior</span>
        <span><kbd>RB</kbd> Teclado</span>
        <span><kbd>Start</kbd> {store.id === "sgdb" ? "Voltar ao launcher" : "Sair da loja"}</span>
      </footer>
    </div>
  );
}
