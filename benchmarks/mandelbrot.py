w = 120
h = 120
max_iter = 50
total = 0
for y in range(h):
    for x in range(w):
        cx = x * 3.0 / w - 2.0
        cy = y * 2.0 / h - 1.0
        zx = 0.0
        zy = 0.0
        it = 0
        while it < max_iter:
            nx = zx * zx - zy * zy + cx
            ny = 2.0 * zx * zy + cy
            zx = nx
            zy = ny
            if zx * zx + zy * zy > 4.0:
                break
            it += 1
        total += it
print(total)
