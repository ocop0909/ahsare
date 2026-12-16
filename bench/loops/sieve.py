n = 3000000
flags = [True for i in range(n)]
flags[0] = False
flags[1] = False
i = 2
while i * i < n:
    if flags[i]:
        j = i * i
        while j < n:
            flags[j] = False
            j += i
    i += 1
count = 0
for f in flags:
    if f:
        count += 1
print(count)
