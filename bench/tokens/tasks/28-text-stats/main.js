const text = "a b\nc d e\nf";
const lines = text.split("\n").length;
const words = text.split(/\s+/).length;
console.log(`lines=${lines} words=${words} chars=${text.length}`);
