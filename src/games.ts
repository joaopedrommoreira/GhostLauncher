export type Game = {
  id: string;
  title: string;
  source: string;
  hours: number;
  /** Dias desde a última vez jogado; null = nunca. */
  lastPlayed: number | null;
  color: string;
  /** Só jogos da Steam podem ser abertos por enquanto. */
  appid?: number;
  /** Identificador de um jogo da Epic. */
  epicId?: string;
  /** false = está na conta Steam, mas não neste PC. */
  installed?: boolean;
  /** Presente enquanto a Steam está baixando (bytes). */
  download?: { done: number; total: number; paused: boolean };
  cover?: string;
};

// Jogos inventados, mostrados quando não há biblioteca para ler.
export const SAMPLE_GAMES: Game[] = [
  { id: "farol", title: "O Último Farol", source: "Exemplo", hours: 14, lastPlayed: 1, color: "#e8b23a" },
  { id: "orbita", title: "Órbita Baixa", source: "Exemplo", hours: 52, lastPlayed: 3, color: "#3fa7a0" },
  { id: "feira", title: "Feira da Meia-Noite", source: "Exemplo", hours: 0, lastPlayed: null, color: "#c8547a" },
  { id: "trilhos", title: "Trilhos de Sal", source: "Exemplo", hours: 7, lastPlayed: 12, color: "#6c7be0" },
  { id: "capivara", title: "Capivara Rally", source: "Exemplo", hours: 23, lastPlayed: 2, color: "#d9663f" },
  { id: "arquivo", title: "Arquivo Submerso", source: "Exemplo", hours: 31, lastPlayed: 40, color: "#5aa86a" },
  { id: "vidro", title: "Jardim de Vidro", source: "Exemplo", hours: 3, lastPlayed: 90, color: "#a06cd5" },
  { id: "norte", title: "Vento Norte", source: "Exemplo", hours: 0, lastPlayed: null, color: "#4a90c8" },
];
