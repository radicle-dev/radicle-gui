// Splits `text` into lowercase words. Any character that is not a letter or
// a digit separates words, so "Mary-Jane" is two words.
function words(text: string): string[] {
  return text
    .split(/[^\p{Alphabetic}\p{N}]+/u)
    .filter(word => word !== "")
    .map(word => word.toLowerCase());
}

// Returns true if every word of `query` is inside a word of `name`, ignoring
// case. For example, "mary ja" matches "Mary-Jane Watson".
// Returns false if `query` has no letter or digit.
export function matchesName(query: string, name: string): boolean {
  const parts = words(query);
  const nameWords = words(name);

  return (
    parts.length > 0 &&
    parts.every(part => nameWords.some(word => word.includes(part)))
  );
}
