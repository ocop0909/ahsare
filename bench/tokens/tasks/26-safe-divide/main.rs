fn main() {
    for (a, b) in [(10i32, 2), (5, 0), (9, 3)] {
        match a.checked_div(b) {
            Some(q) => println!("{a} / {b} = {q}"),
            None => println!("{a} / {b} = error: division by zero"),
        }
    }
}
