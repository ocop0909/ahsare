total = 0.0
lines = []
for i in range(300000):
    amount = i * 1.37 + 0.5
    total += amount
    share = (i % 97) / 97
    lines.append(f"{i:>7,} {amount:>14,.2f} {share:6.1%} {i:#x}")
print(len(lines), lines[-1], f"{total:,.2f}")
