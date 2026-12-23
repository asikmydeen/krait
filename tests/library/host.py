import geo
print(geo.area(3,4),geo.greet("w"),geo.shout("abc"),geo.half(3.0),geo.small(3.0),geo.big(2**64-1),geo.neg(True),geo.at(2),geo.deep(1000))
geo.hi()
for f in (lambda:geo.at(9),lambda:geo.area(-1,2),lambda:geo.area(2**31,1),lambda:geo.greet("a\0b")):
    try: print("BAD",f())
    except Exception as e: print(type(e).__name__,e)
print(geo.at(0))
