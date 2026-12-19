with open("input.txt", "w") as f:
    f.write("10\n20\n30")
nums = [int(x) for x in open("input.txt").read().split("\n")]
print(sum(nums))
