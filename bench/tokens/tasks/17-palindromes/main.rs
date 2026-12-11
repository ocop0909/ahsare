fn main() {
    for word in ["level", "hello", "racecar"] {
        let is_palindrome = word.chars().eq(word.chars().rev());
        println!("{word}: {}", if is_palindrome { "yes" } else { "no" });
    }
}
