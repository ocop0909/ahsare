import sys
count = 0
for line in sys.stdin:
    if line.strip():
        count += 1
print(count)
