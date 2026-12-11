const text = "Programming in Ahsare";
const count = [...text.toLowerCase()].filter((ch) =>
  "aeiou".includes(ch),
).length;
console.log(`${count} vowels`);
