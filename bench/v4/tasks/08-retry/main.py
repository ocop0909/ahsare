delay = 100
tries = 0
while True:
    tries += 1
    if tries % 4 == 0:
        break
    delay *= 2
print(f"gave up after {tries} tries, last delay {delay} ms")
