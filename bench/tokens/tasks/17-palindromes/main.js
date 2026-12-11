for (const word of ["level", "hello", "racecar"]) {
  const isPalindrome = word === [...word].reverse().join("");
  console.log(`${word}: ${isPalindrome ? "yes" : "no"}`);
}
