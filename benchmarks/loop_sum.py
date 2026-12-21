n = 20_000_000
x = 12345
for _ in range(n):
    x = (x * 31 + 7) % 1000003
print(x)
