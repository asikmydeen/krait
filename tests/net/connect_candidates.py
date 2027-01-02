"""Run the native address race against a deterministic transport and clock."""
from pathlib import Path
import os
import re
import subprocess
import sys
import tempfile

compiler = Path(sys.argv[1]).resolve()
hooks = {
    "saanru_task_now": "sim_now", "saanru_net_find": "sim_find",
    "freeaddrinfo": "sim_freeaddrinfo", "saanru_net_start": "sim_start",
    "saanru_net_connected": "sim_connected", "saanru_net_free": "sim_free",
    "saanru_watch_register": "sim_register", "saanru_timer_add": "sim_timer",
    "saanru_task_park": "sim_park", "saanru_net_mind": "sim_mind",
}
declarations = """
static int64_t sim_now(void);
static bool sim_find(saanru_net_place*, const char*);
static void sim_freeaddrinfo(struct addrinfo*);
static saanru_net* sim_start(const struct sockaddr*, socklen_t, int*);
static int sim_connected(saanru_net*);
static void sim_free(saanru_net*);
static void sim_register(saanru_loop*, saanru_watch*, bool);
static void sim_timer(saanru_loop*, saanru_task*, int64_t);
static void sim_park(saanru_loop*);
static void sim_mind(void);
"""
with tempfile.TemporaryDirectory() as tmp:
    at = Path(tmp)
    source, exe = at / "race.c", at / "race"
    (at / "main.snru").write_text('mod std;\nfn main() { let result = std::net::connect("127.0.0.1:0"); }\n')
    subprocess.run([compiler, "build", at / "main.snru", "--emit-c", source, "-o", exe], check=True)
    c = source.read_text()
    start = c.index("static saanru_net* saanru_net_race(")
    end = c.index("/* Whether a connection that nobody used", start)
    race = re.sub(r"\b(" + "|".join(hooks) + r")\b", lambda m: hooks[m[0]], c[start:end])
    c = c[:start] + declarations + race + c[end:]
    c = re.sub(r"\bint main\(", "int program_main(", c)
    source.write_text(c + (Path(__file__).with_suffix(".c")).read_text())
    subprocess.run([os.environ.get("CC", "cc"), "-std=c11", "-O1", "-D_GNU_SOURCE", source,
                    "-pthread", "-ldl", "-lm", "-o", exe], check=True)
    subprocess.run([exe], timeout=120, check=True)
