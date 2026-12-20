from collections import defaultdict
by_len = defaultdict(list)
for w in ["ab", "cd", "efg", "h"]:
    by_len[len(w)].append(w)
print(by_len[2], by_len[3], by_len[5], sorted(by_len))
