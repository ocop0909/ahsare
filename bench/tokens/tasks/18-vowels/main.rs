fn main() {
    let text = "Programming in Ahsare";
    let count = text
        .to_lowercase()
        .chars()
        .filter(|c| "aeiou".contains(*c))
        .count();
    println!("{count} vowels");
}
