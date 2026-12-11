from math import gcd, lcm

for a, b in [(12, 18), (21, 6), (17, 5)]:
    print(f"gcd({a}, {b}) = {gcd(a, b)}, lcm = {lcm(a, b)}")
