def hanoi(n, src, dst, via):
    if n:
        hanoi(n - 1, src, via, dst)
        print(f"Move disk {n} from {src} to {dst}")
        hanoi(n - 1, via, dst, src)


hanoi(3, "A", "C", "B")
