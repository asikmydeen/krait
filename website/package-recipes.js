export const packageRecipes = [
  {
    id: 'json',
    label: 'JSON',
    packages: ['json'],
    title: 'Transform a JSON event',
    description:
      'Parse a sensor event, read its typed fields, and emit compact JSON with two new fields.',
    file: 'main.snru',
    source: String.raw`mod std;
mod json;
use std::result::Result;

fn main() -> Result<(), String> {
    let event = json::parse_strict("{\"sensor\":\"roof\",\"reading\":21}")?;
    let reading = event.get_int("reading")?;
    let output = event.with("unit", json::text("C"))
        .with("warm", json::Value::Bool(reading >= 20));
    println(output.to_text());
    Result::Ok(())
}`,
    command: 'saanru install json\nsaanru run',
    result: '{"sensor":"roof","reading":21,"unit":"C","warm":true}',
    note: 'Use parse_strict when an input object must reject duplicate keys.',
  },
  {
    id: 'args',
    label: 'CLI arguments',
    packages: ['args'],
    title: 'Build a command-line interface',
    description:
      'Declare a positional argument and a flag. The same definition supplies the help text.',
    file: 'main.snru',
    source: String.raw`mod std;
mod args;
use std::result::Result;

fn main() -> Result<(), String> {
    let cli = args::command("greet", "Print a greeting")
        .flag("u", "upper", "use upper case")
        .argument("NAME", "who to greet");
    let given = cli.parse()?;
    if given.has("help") {
        println(cli.help());
        return Result::Ok(());
    }
    let line = format("Hello, {}!", [given.get_text("NAME")?]);
    println(if given.has("upper") { line.upper() } else { line });
    Result::Ok(())
}`,
    command: 'saanru install args\nsaanru run -- --upper Saanru',
    result: 'HELLO, SAANRU!',
    note: 'Run saanru run -- --help to view help for this program.',
  },
  {
    id: 'sqlite',
    label: 'SQLite',
    packages: ['sqlite'],
    title: 'Query an in-memory database',
    description:
      'Insert a row with a prepared statement, then bind a parameter and read the resulting integer column.',
    file: 'main.snru',
    source: String.raw`mod std;
mod sqlite;
use std::result::Result;

fn main() -> Result<(), String> {
    let db = sqlite::open(":memory:")?;
    db.run("create table jobs(name text, minutes integer)")?;
    let insert = db.prepare("insert into jobs values (?, ?)")?;
    insert.bind_text(1, "Compile");
    insert.bind_int(2, 4);
    insert.run()?;

    let query = db.prepare("select minutes from jobs where name = ?")?;
    query.bind_text(1, "Compile");
    while query.next()? {
        println("Compile:", query.get_int("minutes")?, "minutes");
    }
    Result::Ok(())
}`,
    command: 'saanru install sqlite\nsaanru run',
    result: 'Compile: 4 minutes',
    note: 'Requires a native build on macOS or Linux and the system SQLite library. On Debian or Ubuntu, install libsqlite3-dev.',
  },
  {
    id: 'csv',
    label: 'CSV',
    packages: ['csv'],
    title: 'Summarize a CSV table',
    description:
      'Read a quoted field that contains a comma and total the values in a named column.',
    file: 'main.snru',
    source: String.raw`mod std;
mod csv;
use std::result::Result;

fn main() -> Result<(), String> {
    let rows = csv::table("item,units\n\"Tea, loose leaf\",3\nCoffee,4\n")?;
    let mut units = 0;
    for i in 0..rows.len() {
        units += rows.get(i, "units").to_int();
    }
    println(rows.get(0, "item"));
    println("Total units:", units);
    Result::Ok(())
}`,
    command: 'saanru install csv\nsaanru run',
    result: 'Tea, loose leaf\nTotal units: 7',
    note: 'For large files, csv::open streams rows instead of loading the whole table.',
  },
  {
    id: 'dates',
    label: 'Dates',
    packages: ['dates'],
    title: 'Work with calendar dates and UTC',
    description: 'Find a due date one month later and convert a meeting time with an offset to UTC.',
    file: 'main.snru',
    source: String.raw`mod std;
mod dates;
use std::result::Result;

fn main() -> Result<(), String> {
    let due = dates::parse("2028-01-31")?.add_months(1);
    let meeting = dates::parse_time("2028-02-29T09:30:00-08:00")?;
    println("Due date:", due.to_text());
    println("Meeting in UTC:", meeting.to_text());
    Result::Ok(())
}`,
    command: 'saanru install dates\nsaanru run',
    result: 'Due date: 2028-02-29\nMeeting in UTC: 2028-02-29T17:30:00Z',
    note: 'Month arithmetic uses the last valid day when the new month is shorter.',
  },
  {
    id: 'dsp',
    label: 'Audio DSP',
    packages: ['dsp'],
    title: 'Find the peak of a tone',
    description:
      'Generate a short sine wave in memory and locate its strongest frequency using an FFT spectrum.',
    file: 'main.snru',
    source: String.raw`mod std;
mod dsp;
use std::vec::Vec;

fn main() {
    let size = 256;
    let rate = 8192;
    let mut samples: Vec<f64> = Vec::new();
    for i in 0..size {
        let t = (i as f64) / (rate as f64);
        samples.push(sin(2.0 * dsp::PI * 1024.0 * t));
    }

    let spectrum = dsp::Spectrum::new(size).of(&samples);
    let mut peak = 0;
    for i in 1..spectrum.len() {
        if spectrum[i] > spectrum[peak] { peak = i; }
    }
    println("Peak:", peak * rate / size, "Hz");
}`,
    command: 'saanru install dsp\nsaanru run',
    result: 'Peak: 1024 Hz',
    note: 'The recipe synthesizes its own samples and needs no audio device.',
  },
];
