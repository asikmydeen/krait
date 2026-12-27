"""Compare the actual Dispatch calendar module with the proleptic Gregorian calendar."""
import argparse
import calendar
import hashlib
from pathlib import Path
import shutil
import subprocess
import tempfile

p = argparse.ArgumentParser()
p.add_argument('app', type=Path, help='Dispatch app/ after installing its Rust packages')
p.add_argument('--krait', default='krait')
args = p.parse_args()
app = args.app.resolve()
krait = shutil.which(args.krait)
if not krait:
    p.error('Krait executable is missing')

cases = {}
for year in [*range(400), 1900, 2000, 2001, 2024, 2025, 9999]:
    for month in range(14):
        for day in range(33):
            key = f'{year:04d}-{month:02d}'
            valid = 1 <= month <= 12 and 1 <= day <= calendar.monthrange(year, month)[1]
            cases[f'{key}-{day:02d}'] = key if valid else '-'
for spelling in ['', ' 2024-02-29', '2024-02-29 ', '+024-02-29', '2024-2-29',
                 '2024-02-9', '2024-02-29T00:00:00', '2024/02/29', '２０２４-02-29',
                 '2024-０2-29', '10000-01-01', '-001-02-29', '0000-0a-02',
                 '2024-\t2-09', '+000000-02-29']:
    cases[spelling] = '-'
data = ('\n'.join(cases) + '\nEND\n').encode()
expected = ('\n'.join(cases.values()) + '\n').encode()
with tempfile.TemporaryDirectory(prefix='dispatch-calendar-') as tmp:
    work = Path(tmp)
    (work/'src').mkdir()
    (work/'interop').mkdir()
    (work/'.krait').mkdir()
    (work/'krait.toml').write_text('[package]\nname = "calendar_check"\nversion = "0.1.0"\n')
    (work/'interop/rust').symlink_to(app/'interop/rust', target_is_directory=True)
    (work/'.krait/rust').symlink_to(app/'.krait/rust', target_is_directory=True)
    shutil.copyfile(app/'src/calendar.kr', work/'src/calendar.kr')
    (work/'src/main.kr').write_text('''mod std;
mod calendar;
use std::result::Result;
fn main() {
    let mut value = read_line();
    while value != "END" {
        match calendar::month_key(value) {
            Result::Ok(key) => println(key),
            Result::Err(_) => println("-"),
        }
        value = read_line();
    }
}
''')
    subprocess.run([krait, 'build', 'src/main.kr', '-o', work/'check'], cwd=work, check=True)
    actual = subprocess.check_output([work/'check'], input=data, timeout=60)
if actual != expected:
    for date, want, have in zip(cases, cases.values(), actual.decode().splitlines()):
        if have != want:
            raise SystemExit(f'{date!r}: expected {want!r}, got {have!r}')
    raise SystemExit('Calendar output length differs')
print(f'{len(cases)} cases; {sum(v != "-" for v in cases.values())} accepted; '
      f'input sha256 {hashlib.sha256(data).hexdigest()}; output sha256 {hashlib.sha256(actual).hexdigest()}')
