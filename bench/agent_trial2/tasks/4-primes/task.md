# Facts about the primes up to a limit

`limit.txt` (in the current directory) holds one integer `N`, between 0 and 3000000.

Print:

```
primes=<how many primes are <= N>
largest=<the largest prime <= N>
twins=<how many pairs (p, p + 2) have both numbers prime and p + 2 <= N>
gap=<the largest difference between two consecutive primes <= N> after <the smaller prime of the first such pair>
```

When there is no prime (N < 2) print only `primes=0`. When there is exactly one prime (N = 2) leave out the `gap` line. The program must finish within a few seconds for N = 3000000.

For the file given here (N = 100) the output is:

```
primes=25
largest=97
twins=8
gap=8 after 89
```
