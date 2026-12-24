# Two lists put together as keys and values.
keys = ["k" + str(i) for i in range(300000)]
values = list(range(300000))
lookup = dict(zip(keys, values))
pairs = dict([(v, k) for k, v in lookup.items() if v < 1000])
print(len(lookup), lookup["k299999"], len(pairs))
