import threading
import guest

print(guest.on_main(), guest.twice(21), guest.shown(0.5), guest.item(1))
for wrong in (lambda: guest.fails("no"), lambda: guest.item(3)):
    try:
        wrong()
    except guest.KraitError as e:
        print(str(e).replace("guest.kr", "FILE"))
threads = [threading.Thread(target=guest.add_many, args=(500,)) for _ in range(4)]
for t in threads:
    t.start()
for t in threads:
    t.join()
print(guest.add_many(0), guest.add_many(1), guest.twice(4))
for divisor in (4, 0):
    try:
        print(guest.lends(divisor))
    except guest.KraitError as e:
        print(str(e).replace("guest.kr", "FILE"))
    fill = [bytes(8000 + i) for i in range(100)]
    print(guest.first_kept())
    try:
        print(guest.call_kept())
    except guest.KraitError as e:
        print(str(e).replace("guest.kr", "FILE"))
    print("kept", guest.forget())
