// The Rust side of the comparison of Lua: runs scripts in the app's own `Defines` and tells what they left.
//   lua LIST: a case a line, `name>file` for each script, tabs between them. All scripts of a line run in one Lua.
// `lua.sh` builds it inside the crate, because it reads private fields.
mod defines {
    include!("../src/lib.rs");

    use std::collections::HashMap;
    use std::fmt::Write;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().fold(String::new(), |mut out, byte| { write!(out, "{byte:02x}").unwrap(); out })
    }

    fn on_one_line(error: impl std::fmt::Display) -> String {
        error.to_string().replace('\n', "\\n")
    }

    struct Walk {
        numbers: HashMap<usize, usize>,
        tables: Vec<Table>,
    }

    impl Walk {
        fn value(&mut self, value: &Value) -> String {
            match value {
                Value::Nil => "nil".into(),
                Value::Boolean(held) => held.to_string(),
                Value::Integer(number) => format!("i{number}"),
                Value::Number(number) => if number.is_nan() { "nan".into() } else { format!("n{:016x}", number.to_bits()) },
                Value::String(text) => format!("'{}'", hex(&text.as_bytes())),
                Value::Table(table) => {
                    let id = table.to_pointer() as usize;
                    let next = self.numbers.len();
                    let number = *self.numbers.entry(id).or_insert_with(|| { self.tables.push(table.clone()); next });
                    format!("#{number}")
                }
                other => other.type_name().into(),
            }
        }

        fn all(&mut self, out: &mut String) {
            let mut at = 0;
            while at < self.tables.len() {
                let table = self.tables[at].clone();
                writeln!(out, "  table {at}").unwrap();
                for pair in table.pairs::<Value, Value>() {
                    let (key, value) = pair.unwrap();
                    let key = self.value(&key);
                    let value = self.value(&value);
                    writeln!(out, "    {key} = {value}").unwrap();
                }
                at += 1;
            }
        }
    }

    pub fn tell(scripts: &[(String, Vec<u8>)], asked: &[(String, String)]) -> String {
        let mut out = String::new();
        let defines = Defines::new().unwrap();
        for (name, source) in scripts {
            match defines.run(name, source) {
                Ok(()) => writeln!(out, "  ran").unwrap(),
                Err(error) => writeln!(out, "  failed {}", hex(error.to_string().as_bytes())).unwrap(),
            }
        }
        let root = match defines.lua.globals().get::<Value>("NDefines") {
            Ok(root) => root,
            // A Lua at its memory limit answers nothing any more.
            Err(error) => { writeln!(out, "  no answer: {}", on_one_line(error)).unwrap(); return out; }
        };
        let own = !defines.lua.globals().raw_get::<Value>("NDefines").unwrap().is_nil();
        let mut walk = Walk { numbers: HashMap::new(), tables: Vec::new() };
        writeln!(out, "  NDefines {} own {own}", walk.value(&root)).unwrap();
        walk.all(&mut out);
        for (section, name) in asked {
            let mut walk = Walk { numbers: HashMap::new(), tables: Vec::new() };
            let told = defines.value(section, name).map_or_else(on_one_line, |value| walk.value(&value));
            writeln!(out, "  {section}.{name} {told}").unwrap();
            let text = defines.text(section, name).unwrap_or_else(on_one_line);
            writeln!(out, "  text {text}").unwrap();
            let number = defines.number(section, name).map_or_else(on_one_line, |number| format!("{:016x}", number.to_bits()));
            writeln!(out, "  number {number}").unwrap();
            // Past metatables, by the name and by the number it may be.
            let raw = |key: Value| match &root {
                Value::Table(root) => match root.raw_get::<Value>(section.as_str()).unwrap() {
                    Value::Table(table) => table.raw_get::<Value>(key).unwrap(),
                    _ => Value::Nil,
                },
                _ => Value::Nil,
            };
            let mut walk = Walk { numbers: HashMap::new(), tables: Vec::new() };
            let by_name = walk.value(&raw(Value::String(defines.lua.create_string(name).unwrap())));
            let by_number = name.parse::<f64>().map_or_else(|_| "none".into(), |number| walk.value(&raw(Value::Number(number))));
            writeln!(out, "  raw {by_name} {by_number}").unwrap();
        }
        // The copy into another Lua that `with_graphics_of` makes, without its choices.
        let other = Defines::new().unwrap();
        match Copier::new(&other.lua).copy(root) {
            Err(error) => writeln!(out, "  copy {error}").unwrap(),
            Ok(copy) => {
                other.lua.globals().raw_set("NDefines", copy).unwrap();
                let root = other.lua.globals().raw_get::<Value>("NDefines").unwrap();
                let mut walk = Walk { numbers: HashMap::new(), tables: Vec::new() };
                writeln!(out, "  copy {}", walk.value(&root)).unwrap();
                walk.all(&mut out);
            }
        }
        out
    }
}

fn main() {
    let list = std::fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap();
    for line in list.lines().filter(|line| !line.is_empty()) {
        let scripts: Vec<(String, Vec<u8>)> = line.split('\t').map(|part| part.split_once('>').unwrap()).map(|(name, file)| (name.to_owned(), std::fs::read(file).unwrap())).collect();
        let asked: Vec<(String, String)> = scripts.iter().flat_map(|(_, source)| String::from_utf8_lossy(source).lines().filter_map(|line| line.strip_prefix("--? ").map(str::to_owned)).collect::<Vec<_>>()).filter_map(|line| line.trim().split_once(' ').map(|(a, b)| (a.to_owned(), b.to_owned()))).collect();
        println!("{}", line.split('\t').map(|part| part.split_once('>').unwrap().0).collect::<Vec<_>>().join(" "));
        print!("{}", defines::tell(&scripts, &asked));
    }
}
