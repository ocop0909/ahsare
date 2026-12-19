def save(path, items):
    with open(path, "w") as f:
        for item in items:
            f.write(str(item) + "\n")

def load(path):
    with open(path) as f:
        return [int(line) for line in f.read().split()]

def main():
    save("nums.txt", [4, 5, 6])
    print(sum(load("nums.txt")))

main()
