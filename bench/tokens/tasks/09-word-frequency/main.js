const text = "the quick brown fox jumps over the lazy dog the fox";
const counts = {};
for (const word of text.split(" ")) {
  counts[word] = (counts[word] ?? 0) + 1;
}
for (const word of Object.keys(counts).sort()) {
  console.log(`${word}: ${counts[word]}`);
}
