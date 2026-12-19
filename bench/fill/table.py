# A table filled from its neighbours, the way a dynamic-programming answer is built:
# the length of the longest common subsequence of two lists of 1500 numbers.
n = 1500
a = [(i * 7919) % 13 for i in range(n)]
b = [(i * 104729) % 13 for i in range(n)]
dp = [[0 for k in range(n + 1)] for i in range(n + 1)]
for i in range(1, n + 1):
    for k in range(1, n + 1):
        if a[i - 1] == b[k - 1]:
            dp[i][k] = dp[i - 1][k - 1] + 1
        else:
            up = dp[i - 1][k]
            left = dp[i][k - 1]
            if up > left:
                dp[i][k] = up
            else:
                dp[i][k] = left
print(dp[n][n], dp[n // 2][n // 2], dp[1][n])
