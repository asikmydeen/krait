#!/usr/bin/env python3
"""Prints a page with the classes of Tailwind that `class_compare.py` and `app` use.

`tailwind.css` is what Tailwind makes of it. To write it again, in an empty folder:

    npm i tailwindcss @tailwindcss/cli
    python3 .../tests/ui/tailwind_classes.py > page.html
    echo '@import "tailwindcss";' > in.css
    npx @tailwindcss/cli -i in.css -o .../tests/ui/tailwind.css
"""

SIZES = "0 px 0.5 1 2 3 4 6 8 12".split()
HUES = "slate gray zinc red orange amber yellow lime green emerald teal cyan sky blue indigo violet purple fuchsia pink rose".split()
STATES = "hover focus focus-visible focus-within active disabled checked dark md lg max-md sm motion-reduce dark:hover md:hover md:max-lg min-[500px] max-[600px] not-hover dark:md enabled placeholder-shown".split()
IN_STATES = "p-2 p-8 m-1 gap-4 w-16 w-full hidden flex-row flex-col grid-cols-3 text-xl text-red-500 bg-blue-700 bg-slate-900 underline font-bold border-2 rounded-xl shadow-lg ring-2 opacity-50 items-center justify-between leading-8 tracking-wide outline-2 border-green-600".split()


def with_all(name, values):
    return ["%s-%s" % (name, v) for v in values.split()]


def classes():
    out = []
    for name in "p px py pt pr pb pl m mx my mt mr mb ml gap gap-x gap-y".split():
        out += ["%s-%s" % (name, s) for s in SIZES]
    out += ["-m%s-%s" % (side, s) for side in ("", "t", "l") for s in ("1", "2", "4")]
    out += "mx-auto my-auto ml-auto mt-auto mr-auto mb-auto".split()
    for name in "w h min-w min-h max-w max-h basis size".split():
        out += with_all(name, "0 4 10 16 24 40 64 full 1/2 1/3 3/4")
    out += "w-auto w-fit w-min w-max w-screen h-screen min-h-screen max-w-xs max-w-md max-w-none min-w-0 w-[37px] h-[3.5rem] w-[calc(50%-10px)] max-w-[80vw]".split()
    out += "grow grow-0 shrink shrink-0 flex-1 flex-auto flex-none flex-initial flex-wrap flex-nowrap flex-row flex-col order-1 order-2 -order-1 order-first order-last".split()
    out += with_all("items", "start center end stretch baseline") + with_all("self", "auto start center end stretch")
    out += with_all("justify", "start center end between around evenly") + with_all("content", "start center end between around evenly stretch")
    out += with_all("justify-items", "start center end stretch") + with_all("justify-self", "auto start center end stretch")
    out += "place-items-center place-content-center place-self-center".split()
    out += with_all("grid-cols", "1 2 3 4 6 12") + with_all("grid-rows", "1 2 3") + with_all("col-span", "1 2 3")
    out += "grid-cols-[1fr_2fr] grid-cols-[100px_1fr] grid-cols-none auto-rows-fr auto-rows-min auto-cols-fr col-span-full col-start-2 row-span-2 row-start-1".split()
    out += "flex grid hidden block relative absolute".split()
    for name in "top left right bottom inset inset-x inset-y".split():
        out += with_all(name, "0 2 4 1/2")
    out += "-top-1 -left-2 overflow-hidden overflow-auto overflow-visible overflow-scroll aspect-square aspect-video".split()
    out += with_all("text", "xs sm base lg xl 2xl 3xl 5xl left center right start end") + with_all("leading", "none tight snug normal relaxed loose 4 6 8")
    out += with_all("tracking", "tighter tight normal wide wider widest") + with_all("font", "thin light normal medium semibold bold black sans serif mono")
    out += "text-[13px] text-sm/6 text-lg/tight italic not-italic underline overline line-through no-underline truncate text-ellipsis text-clip".split()
    out += "line-clamp-1 line-clamp-2 line-clamp-3 line-clamp-none whitespace-nowrap whitespace-normal whitespace-pre-wrap".split()
    for hue in HUES:
        out += ["bg-%s-%d" % (hue, n) for n in (50, 100, 200, 300, 400, 500, 600, 700, 800, 900, 950)]
        for n in (300, 500, 800):
            out += ["text-%s-%d" % (hue, n), "border-%s-%d" % (hue, n)]
    out += "bg-white bg-black bg-transparent bg-current text-white text-black text-current border-transparent border-current border-white".split()
    out += "bg-[#1da1f2] bg-[rgb(20,30,40)] bg-[hsl(200_50%_40%)] text-white/50 bg-black/10 bg-blue-500/25 bg-red-500/[0.35] border-slate-900/20 border-t-red-500 border-l-blue-500".split()
    out += "border border-0 border-2 border-4 border-t border-b-2 border-l-4 border-r border-x border-y border-solid".split()
    out += "rounded rounded-none rounded-sm rounded-md rounded-lg rounded-xl rounded-2xl rounded-full rounded-t-lg rounded-br-xl rounded-l-md rounded-tl-3xl rounded-[7px]".split()
    out += "shadow shadow-xs shadow-sm shadow-md shadow-lg shadow-xl shadow-2xl shadow-none shadow-inner inset-shadow-sm shadow-blue-500/50".split()
    out += "ring ring-1 ring-2 ring-4 ring-inset ring-blue-500 ring-offset-2 ring-black/5".split() + with_all("opacity", "0 5 25 50 75 100")
    out += "invisible visible outline outline-2 outline-hidden outline-none outline-offset-2 outline-red-500 select-none".split()
    out += with_all("cursor", "pointer default text not-allowed move wait grab")
    out += "bg-linear-to-r bg-linear-to-b bg-linear-to-tr bg-linear-45 from-red-500 via-green-500 to-blue-500 from-10% to-90% bg-none".split()
    out += ["%s:%s" % (s, c) for s in STATES for c in IN_STATES]
    out += "!p-2 p-2! !hidden bg-red-500! dark:text-slate-300 size-4".split()
    return list(dict.fromkeys(out))


if __name__ == "__main__":
    print('<div class="%s"></div>' % " ".join(classes()))
