from itertools import groupby, product, combinations, chain, accumulate, permutations, islice, count
print(list(combinations([1,2,3], 2)))
print(list(product("ab", [1,2])))
print(list(chain([1], [2,3])), list(accumulate([1,2,3])))
for k, g in groupby(sorted(["aa","b","cc","d"], key=len), key=len):
    print(k, list(g))
print(list(permutations([1,2,3]))[:2], list(islice(count(5), 3)))
