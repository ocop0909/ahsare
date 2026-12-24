# A map from a comprehension: every number to its text.
names = {i: str(i) for i in range(500000)}
print(len(names), names[499999])
