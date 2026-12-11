fn grade(score: u32) -> char {
    match score {
        90.. => 'A',
        80..=89 => 'B',
        70..=79 => 'C',
        60..=69 => 'D',
        _ => 'F',
    }
}

fn main() {
    for score in [95, 82, 67, 45] {
        println!("{score}: {}", grade(score));
    }
}
