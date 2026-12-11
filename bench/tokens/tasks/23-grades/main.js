function grade(score) {
  if (score >= 90) return "A";
  if (score >= 80) return "B";
  if (score >= 70) return "C";
  if (score >= 60) return "D";
  return "F";
}

for (const score of [95, 82, 67, 45]) {
  console.log(`${score}: ${grade(score)}`);
}
