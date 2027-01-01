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
STATES = "hover focus focus-visible focus-within active disabled checked dark md lg max-md sm motion-reduce dark:hover md:hover md:max-lg min-[500px] max-[600px] not-hover dark:md enabled placeholder-shown @xs @md @max-sm @min-[150px] @xs/main @max-xs/main hover:@xs portrait landscape [@media(min-height:500px)]".split()
IN_STATES = "p-2 p-8 m-1 gap-4 w-16 w-full hidden flex-row flex-col grid-cols-3 text-xl text-red-500 bg-blue-700 bg-slate-900 underline font-bold border-2 rounded-xl shadow-lg ring-2 opacity-50 items-center justify-between leading-8 tracking-wide outline-2 border-green-600 scale-105 -translate-y-1 rotate-6 blur-sm grayscale transition duration-300 animate-none animate-pulse".split()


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
    out += "bg-radial bg-radial-[at_50%_75%] bg-radial-[circle_at_25%_25%]".split()
    out += "bg-conic bg-conic-180 bg-conic/decreasing bg-conic-[from_45deg_at_25%_25%] bg-linear-to-r/oklch bg-linear-45/srgb bg-linear-to-r/longer bg-radial/hsl bg-linear-[25deg,red_5%,yellow_60%,lime_90%,teal]".split()
    out += "bg-[repeating-linear-gradient(45deg,red_0_10px,blue_10px_20px)] bg-[conic-gradient(red,blue)] bg-[linear-gradient(#0008,#0000),repeating-radial-gradient(circle,red,blue_20px)]".split()
    out += with_all("mix-blend", "normal multiply screen overlay darken lighten color-dodge color-burn hard-light soft-light difference exclusion hue saturation color luminosity plus-lighter")
    out += "isolate isolation-auto bg-blend-normal bg-blend-multiply bg-blend-luminosity".split()
    for name in ("translate", "translate-x", "translate-y"):
        out += with_all(name, "0 px 2 4 1/2 full") + ["-%s-%s" % (name, s) for s in ("1", "4", "1/2", "full")]
    out += "translate-z-4 -translate-z-px translate-3d translate-none translate-x-[13px] translate-y-[10%]".split()
    out += with_all("rotate", "0 1 3 6 12 45 90 180 none [17deg] [0.2turn]") + "-rotate-6 -rotate-90 rotate-x-45 -rotate-x-30 rotate-y-60 rotate-y-180 rotate-z-12".split()
    out += with_all("scale", "0 50 95 105 150 none 3d [1.7] [1.2_0.8]") + "scale-x-50 -scale-x-100 scale-y-75 scale-y-125 scale-z-50".split()
    out += "skew-x-12 -skew-y-6 skew-3 skew-x-[7deg] transform transform-gpu transform-cpu transform-none transform-3d transform-flat transform-[rotate(10deg)_skewX(5deg)] transform-[skew(10deg,20deg)_translateX(5px)] transform-[matrix(1,0.2,-0.3,0.9,10,-5)] transform-[matrix3d(1,0,0.2,0.001,0,1,0,0,-0.2,0,1,0,5,6,7,1)] transform-[rotate3d(1,2,-1,40deg)] rotate-[1_1_0_50deg]".split()
    out += with_all("origin", "center top top-right right bottom-right bottom bottom-left left top-left [33%_75%] [5px_1rem] [10px_20%_30px]")
    out += with_all("perspective", "dramatic near normal midrange distant none [750px]") + with_all("perspective-origin", "center top bottom-right left [30%_40px]")
    out += "backface-hidden backface-visible".split()
    for before in ("", "backdrop-"):
        out += with_all(before + "blur", "none xs sm md lg xl 2xl 3xl [2px]") + with_all(before + "brightness", "0 50 100 125") + with_all(before + "contrast", "0 50 150")
        out += with_all(before + "hue-rotate", "15 90 180") + ["-%shue-rotate-60" % before] + with_all(before + "saturate", "0 50 150")
        out += [before + c for c in "blur grayscale grayscale-0 grayscale-50 invert invert-0 invert-20 sepia sepia-0 sepia-50".split()]
    out += with_all("drop-shadow", "xs sm md lg xl 2xl none red-500 blue-500/50 [0_2px_3px_red]") + "drop-shadow filter filter-none filter-[blur(2px)_invert(20%)] backdrop-filter backdrop-filter-none".split() + with_all("backdrop-opacity", "20 50 95")
    out += "transition transition-all transition-colors transition-opacity transition-shadow transition-transform transition-none transition-[width,height] transition-[left] transition-discrete".split()
    out += with_all("duration", "0 75 150 300 700 1000 initial [2.5s]") + with_all("delay", "0 75 150 1000 [2s]")
    out += with_all("ease", "linear in out in-out initial [steps(4,start)] [cubic-bezier(0.95,0.05,0.795,0.035)] [linear(0,0.25_30%,1)]")
    out += with_all("animate", "spin ping pulse bounce none [spin_3s_ease-in_2_reverse_both]") + "pointer-events-none pointer-events-auto will-change-transform".split()
    out += "bg-conic-[from_45deg,red,blue] bg-radial-[at_25%_25%] bg-blend-screen".split()
    out += "sticky bg-[url(dots.png)] bg-[url(dots.png),linear-gradient(red,blue)] bg-[url('flag.png'),url(dots.png)]".split()
    out += with_all("bg", "auto cover contain center top bottom left right top-left bottom-right repeat no-repeat repeat-x repeat-y repeat-round repeat-space")
    out += "bg-size-[20px] bg-size-[50%_auto] bg-size-[auto_30px] bg-size-[10px_50%,cover] bg-position-[10px_20%] bg-position-[right_5px_bottom_25%] bg-[length:13px_7px] bg-[position:-4px_60%]".split()
    out += ["[clip-path:%s]" % c for c in "none inset(10px) inset(10%_20px_0_5px) inset(5px_round_12px) inset(0_10%_round_50%_10px/20px) circle() circle(40%) circle(30px_at_25%_20px) circle(farthest-side_at_10px_10px) ellipse() ellipse(50%_30%) ellipse(20px_closest-side_at_60%_50%) polygon(50%_0,100%_100%,0_100%) polygon(evenodd,50%_0,80%_100%,0_40%,100%_40%,20%_100%)".split()]
    out += ["%s:%s" % (s, c) for s in STATES for c in IN_STATES]
    out += "!p-2 p-2! !hidden bg-red-500! dark:text-slate-300 size-4".split()
    out += "@container @container/main @container-normal".split()
    return list(dict.fromkeys(out))


if __name__ == "__main__":
    print('<div class="%s"></div>' % " ".join(classes()))
