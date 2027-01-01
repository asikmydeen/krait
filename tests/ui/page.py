"""A page as people write it with Tailwind, for `class_compare.py --page`.

`page.css` is what `saanru ui css` made of it. After a change, with npm on the PATH:

    python3 tests/ui/page.py target/release/saanru
"""

import os
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
PAGE_CSS = os.path.join(HERE, "page.css")


def page(state):
    """The state is that of the one button that a test can point at."""
    from class_compare import Node

    row = lambda classes, *inside: Node("row", classes.split(), list(inside))
    column = lambda classes, *inside: Node("column", classes.split(), list(inside))
    text = lambda words, classes="": Node("text", classes.split(), [], words)

    def number(name, value, change, is_good):
        color = "bg-emerald-50 text-emerald-700 dark:bg-emerald-950 dark:text-emerald-300" if is_good else "bg-red-50 text-red-700 dark:bg-red-950 dark:text-red-300"
        return column("flex-1 min-w-40 gap-2 rounded-xl border border-slate-200 bg-white p-4 shadow-sm dark:border-slate-700 dark:bg-slate-800",
                      text(name, "text-sm font-medium text-slate-500 dark:text-slate-400"),
                      row("items-end justify-between gap-2",
                          text(value, "text-2xl font-semibold tracking-tight"),
                          text(change, "rounded-full px-2 py-0.5 text-xs font-medium " + color)))

    def person(name, mail, role, is_last=False):
        line = "" if is_last else " border-b border-slate-100 dark:border-slate-700"
        return row("items-center gap-3 px-4 py-3" + line,
                   column("size-9 shrink-0 items-center justify-center rounded-full bg-indigo-100 dark:bg-indigo-900", text(name[0], "text-sm font-semibold text-indigo-700 dark:text-indigo-200")),
                   column("min-w-0 flex-1", text(name, "truncate text-sm font-medium"), text(mail, "truncate text-xs text-slate-500 dark:text-slate-400")),
                   text(role, "hidden rounded-md bg-slate-100 px-2 py-1 text-xs text-slate-600 sm:flex dark:bg-slate-700 dark:text-slate-300"))

    def link(words, is_on=False):
        color = "bg-slate-900 text-white dark:bg-white dark:text-slate-900" if is_on else "text-slate-600 dark:text-slate-300"
        return text(words, "rounded-lg px-3 py-2 text-sm font-medium " + color)

    save = Node("button", "relative rounded-lg bg-indigo-600 px-4 py-2 text-sm font-semibold text-white shadow-sm hover:bg-indigo-500 active:bg-indigo-700 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-indigo-600 disabled:opacity-50".split(), [], "Invite")
    save.state = state
    return column("min-h-screen bg-slate-50 text-slate-900 md:flex-row dark:bg-slate-900 dark:text-slate-100",
                  column("w-full shrink-0 gap-1 border-b border-slate-200 bg-white p-4 md:w-56 md:border-r md:border-b-0 dark:border-slate-700 dark:bg-slate-800",
                         text("Orchard", "mb-4 text-lg font-bold tracking-tight"),
                         link("Overview", True), link("People"), link("Invoices"), link("Settings")),
                  column("min-w-0 flex-1 gap-6 p-4 sm:p-6 lg:p-8",
                         row("flex-wrap items-center justify-between gap-4",
                             column("gap-1", text("Good morning, Ada", "text-2xl font-bold sm:text-3xl"), text("Here is what happened since yesterday.", "text-sm text-slate-500 dark:text-slate-400")), save),
                         row("flex-wrap gap-4", number("Revenue", "48,120", "+12%", True), number("Orders", "1,204", "+3%", True), number("Refunds", "18", "+6%", False)),
                         column("overflow-hidden rounded-xl border border-slate-200 bg-white shadow-sm dark:border-slate-700 dark:bg-slate-800",
                                row("items-center justify-between border-b border-slate-200 px-4 py-3 dark:border-slate-700", text("Team", "font-semibold"), text("4 people", "text-xs text-slate-500")),
                                person("Ada Lovelace", "ada@example.com", "Owner"), person("Grace Hopper", "grace.brewster.murray.hopper@a-long-name.example.com", "Admin"),
                                person("Alan Turing", "alan@example.com", "Member"), person("Edsger Dijkstra", "edsger@example.com", "Member", True)),
                         text("Numbers are updated every hour. Those of today can still change, because orders of the last minutes may be missing.", "max-w-md text-xs leading-5 text-slate-400")))


def main():
    from class_compare import program

    saanru = os.path.abspath(sys.argv[1])
    with tempfile.TemporaryDirectory() as tmp:
        os.mkdir(os.path.join(tmp, "src"))
        for name, text in [("saanru.toml", '[package]\nname = "page"\n\n[ui]\ntailwind = "src/app.css"\n'), ("src/app.css", '@import "tailwindcss";\n'), ("src/main.snru", program([page(None)]))]:
            with open(os.path.join(tmp, name), "w") as f:
                f.write(text)
        for package in ["tailwindcss@4.3.5", "@tailwindcss/cli@4.3.5"]:
            subprocess.run([saanru, "install", "npm", package], cwd=tmp, check=True, stdout=subprocess.DEVNULL)
        subprocess.run([saanru, "ui", "css"], cwd=tmp, check=True)
        subprocess.run([saanru, "check", "src/main.snru"], cwd=tmp, check=True)
        shutil.copy(os.path.join(tmp, "src/app.tailwind.css"), PAGE_CSS)


if __name__ == "__main__":
    main()
