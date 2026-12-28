/** A letra de um título na estante: sem acento; números e símbolos ficam juntos em "#". */
export function letterOf(title: string) {
  const first = title.trim().normalize("NFD").charAt(0).toUpperCase();
  return first >= "A" && first <= "Z" ? first : "#";
}

/** Posição do primeiro jogo da letra seguinte (step 1) ou anterior (step -1). */
export function jumpLetter(titles: string[], from: number, step: 1 | -1) {
  const letters = titles.map(letterOf);
  if (step === 1) {
    const next = letters.findIndex((letter, i) => i > from && letter !== letters[from]);
    return next === -1 ? from : next;
  }
  const start = letters.indexOf(letters[from]);
  return start === 0 ? 0 : letters.indexOf(letters[start - 1]);
}
