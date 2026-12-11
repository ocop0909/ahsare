fn hanoi(n: u32, src: char, dst: char, via: char) {
    if n > 0 {
        hanoi(n - 1, src, via, dst);
        println!("Move disk {n} from {src} to {dst}");
        hanoi(n - 1, via, dst, src);
    }
}

fn main() {
    hanoi(3, 'A', 'C', 'B');
}
