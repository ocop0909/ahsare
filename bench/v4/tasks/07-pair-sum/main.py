xs = [3, 9, 14, 20, 27]
target = 34
pair = []
for i in range(len(xs)):
    for j in range(i + 1, len(xs)):
        if xs[i] + xs[j] == target:
            pair = [xs[i], xs[j]]
            break
    if pair:
        break
print(f"pair: {pair}")
