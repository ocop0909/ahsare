fn main() {
    let text = "a b\nc d e\nf";
    let lines = text.lines().count();
    let words = text.split_whitespace().count();
    println!("lines={lines} words={words} chars={}", text.chars().count());
}
