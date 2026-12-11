const digits = String(12345);
const sum = [...digits].reduce((acc, d) => acc + Number(d), 0);
const reversed = Number([...digits].reverse().join(""));
console.log(`sum=${sum} reversed=${reversed}`);
