from decimal import Decimal, ROUND_HALF_UP, InvalidOperation, getcontext, localcontext
import decimal

prices = [("tea", Decimal("4.90"), 3), ("cup", Decimal("12.50"), 1), ("jar", Decimal("7.05"), 2)]
total = Decimal("0")
for name, price, n in prices:
    line = price * n
    total += line
    print(f"{name:<6}{price:>8} x {n} = {line:>8.2f}")
tax = (total * Decimal("0.20")).quantize(Decimal("0.01"), rounding=ROUND_HALF_UP)
print(total, tax, total + tax, repr(total), [total, tax], {"total": total})
print(sum(p for _, p, _ in prices), sum([p * n for _, p, n in prices], Decimal(0)))
print(max(p for _, p, _ in prices), min(Decimal(3), Decimal("2.5")), sorted([Decimal(3), Decimal("2.5"), 1]))
print(sorted(prices, key=lambda t: t[1])[0][0], max(prices, key=lambda t: t[1])[0], sorted(prices, key=lambda t: -t[1])[0][0])
print(Decimal(1) / Decimal(3), Decimal(2) ** 10, Decimal("1.1") ** 2, Decimal(7) // 2, Decimal(-7) % 3, 10 - Decimal("0.1"))
print(Decimal("0.1") + Decimal("0.2") == Decimal("0.3"), Decimal(0.1), Decimal("1.0") == 1, Decimal("1.0") == Decimal("1.00"))
print(int(Decimal("7.9")), float(Decimal("7.9")), round(Decimal("2.675"), 2), round(Decimal("2.5")), abs(Decimal(-3)), -Decimal("1.5"), +Decimal("2"))
print("%s and %.1f and %d" % (Decimal("3.14"), Decimal("3.14"), Decimal("3.14")), "%s" % Decimal(1), "{:,.2f}".format(Decimal("1234567.891")), f"{Decimal('0.256'):.1%}")
print({Decimal("1.0"): "one"}[Decimal("1.00")], Decimal(2) in [Decimal("2.0")], len({Decimal("1.0"), Decimal("1.00"), Decimal(2)}))
for text in ["12.3", "abc", ""]:
    try:
        print(Decimal(text))
    except InvalidOperation as e:
        print("bad", repr(text), e)
try:
    Decimal(1) / 0
except ZeroDivisionError as e:
    print("zero", e)
try:
    Decimal(1) + 1.5
except TypeError as e:
    print(e)
with localcontext() as ctx:
    ctx.prec = 5
    print(Decimal(2).sqrt(), Decimal(1) / 7)
getcontext().prec = 10
print(decimal.Decimal(1) / 7, isinstance(total, Decimal), type(total).__name__, type(total), str(total) + " TL")
print(bool(Decimal(0)), "yes" if Decimal("0.00") else "no", not Decimal(1), Decimal("1E+3"), Decimal("1000").normalize(), Decimal("-0.001").quantize(Decimal("0.01")))
print(list(map(float, [Decimal("1.5"), Decimal(2)])), Decimal("3.20").as_tuple(), Decimal("3.20").as_tuple().exponent, any([Decimal(0)]))
def vat(x: Decimal, rate: Decimal = Decimal("0.2")) -> Decimal:
    return x * rate
print(vat(Decimal(10)), 1 < Decimal(2) <= 2, Decimal(5) > 4.5)
