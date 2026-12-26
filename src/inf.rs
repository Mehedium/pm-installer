//! Reads .inf files. Each one says which devices a driver is for, and which files belong to it.

use std::{
    collections::{BTreeSet, HashMap},
    fs, io,
    path::Path,
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inf {
    /// What kind of device it's for, such as `Net`.
    pub class: String,
    pub maker: String,
    /// The year first, so it sorts.
    pub date: String,
    pub version: String,
    pub fits: Vec<Fit>,
    /// The names of the files that belong to it, in small letters. Itself isn't among them.
    pub files: BTreeSet<String>,
    /// The file with its signature, which Windows doesn't go without.
    pub signed: bool,
}

/// A device a driver is for, on 64-bit Windows 10 and 11.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Fit {
    /// In capitals.
    pub id: String,
    /// The first Windows build it's for, and the first one it isn't for anymore.
    pub from: u32,
    pub until: u32,
}

/// No build is this high.
pub const ANY: u32 = u32::MAX;

/// What a list of devices is for, such as `NTamd64.10.0...22000`: a version of Windows, whether
/// it's only for the kind people have at home and at work, and the first build. None if it's for
/// servers, other processors, or a Windows that doesn't exist yet.
fn aim(text: &str) -> Option<((u32, u32), bool, u32)> {
    let parts: Vec<String> = text.split('.').map(|p| p.trim().to_lowercase()).collect();
    let number = |i: usize| -> Option<u32> {
        match parts.get(i).map_or("", String::as_str) {
            "" => Some(0),
            part => part.strip_prefix("0x").map_or_else(|| part.parse().ok(), |hex| u32::from_str_radix(hex, 16).ok()),
        }
    };
    let (version, kind, build) = ((number(1)?, number(2)?), number(3)?, number(5)?);
    (parts[0] == "ntamd64" && version <= (10, 0) && kind <= 1).then_some((version, kind == 1, build))
}

pub fn read(file: &Path) -> io::Result<Inf> {
    fs::read(file).map(|bytes| parse(&decode(&bytes)))
}

fn decode(bytes: &[u8]) -> String {
    let wide = |bytes: &[u8], pair: fn([u8; 2]) -> u16| String::from_utf16_lossy(&bytes.chunks_exact(2).map(|b| pair([b[0], b[1]])).collect::<Vec<_>>());
    match bytes {
        [0xff, 0xfe, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => wide(rest, u16::from_be_bytes),
        [_, 0, ..] => wide(bytes, u16::from_le_bytes),
        _ => String::from_utf8_lossy(bytes).trim_start_matches('\u{feff}').to_owned(),
    }
}

/// Splits at each `at` that isn't inside quotes.
fn split(text: &str, at: char) -> Vec<&str> {
    let mut quoted = false;
    text.split(|c| {
        quoted ^= c == '"';
        c == at && !quoted
    })
    .map(str::trim)
    .collect()
}

/// A line's name and what comes after the `=`. The name is empty when there's no `=`.
type Line = (String, Vec<String>);

pub fn parse(text: &str) -> Inf {
    let mut sections: HashMap<String, Vec<(&str, Vec<&str>)>> = HashMap::new();
    // Lines that go on in the next one end in a backslash.
    let joined = text.replace("\\\r\n", " ").replace("\\\n", " ");
    let mut at = String::new();
    for line in joined.lines() {
        let line = split(line, ';')[0];
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.split(']').next()) {
            at = name.trim().to_lowercase();
        } else if !line.is_empty() {
            let (key, rest) = match split(line, '=')[..] {
                [key, _, ..] => (key, line[line.len().min(key.len())..].trim_start().trim_start_matches('=')),
                _ => ("", line),
            };
            sections.entry(at.clone()).or_default().push((key, split(rest, ',')));
        }
    }
    let none = Vec::new();
    let strings: HashMap<String, &str> = sections.get("strings").unwrap_or(&none).iter().map(|(key, value)| (bare(key).to_lowercase(), value.first().map_or("", |v| bare(v)))).collect();
    let plain = |text: &str| -> String {
        let text = bare(text);
        // Names between percent signs stand for one of the strings.
        text.split('%').enumerate().map(|(i, part)| if i % 2 == 0 { part } else { strings.get(&part.to_lowercase()).copied().unwrap_or("") }).collect::<String>().trim().to_owned()
    };
    let section = |name: &str| -> Vec<Line> { sections.get(&name.to_lowercase()).unwrap_or(&none).iter().map(|(key, values)| (plain(key), values.iter().map(|v| plain(v)).collect())).collect() };

    let mut inf = Inf::default();
    for (key, values) in section("version") {
        let first = values.first().cloned().unwrap_or_default();
        match key.to_lowercase().as_str() {
            "class" => inf.class = first,
            "provider" => inf.maker = first,
            "driverver" => {
                inf.version = values.get(1).cloned().unwrap_or_default();
                if let [month, day, year] = first.split(['/', '-']).collect::<Vec<_>>()[..] {
                    inf.date = format!("{year:0>4}-{month:0>2}-{day:0>2}");
                }
            }
            key if key.starts_with("catalogfile") && !first.is_empty() => {
                inf.signed = true;
                inf.files.insert(first.to_lowercase());
            }
            _ => {}
        }
    }
    for (_, values) in section("manufacturer") {
        let Some((models, aims)) = values.split_first() else { continue };
        // Windows only looks at one of the lists: the one made for the closest version.
        let mut lists: Vec<_> = aims.iter().filter_map(|text| aim(text).map(|a| (a, text))).collect();
        lists.sort();
        let builds: BTreeSet<u32> = lists.iter().map(|((_, _, build), _)| *build).chain([0]).collect();
        for from in &builds {
            let until = builds.range(from + 1..).next().copied().unwrap_or(ANY);
            let Some((_, text)) = lists.iter().rfind(|((_, _, build), _)| build <= from) else { continue };
            for id in section(&format!("{models}.{text}")).into_iter().flat_map(|(_, values)| values.into_iter().skip(1)).filter(|id| !id.is_empty()) {
                inf.fits.push(Fit { id: id.to_uppercase(), from: *from, until });
            }
        }
    }
    inf.fits.sort();
    // The same device in two lists that follow each other is one.
    inf.fits.dedup_by(|b, a| {
        let one = a.id == b.id && b.from <= a.until;
        if one {
            a.until = a.until.max(b.until);
        }
        one
    });
    for list in ["sourcedisksfiles", "sourcedisksfiles.amd64"] {
        for (name, values) in section(list) {
            let name = if name.is_empty() { values.first().cloned().unwrap_or_default() } else { name };
            inf.files.insert(name.rsplit('\\').next().unwrap_or_default().to_lowercase());
        }
    }
    inf.files.remove("");
    inf
}

fn bare(text: &str) -> &str {
    let text = text.trim();
    text.strip_prefix('"').and_then(|t| t.strip_suffix('"')).unwrap_or(text)
}

impl Inf {
    /// Whether it's for the device with this number, on this build of Windows.
    pub fn fits(&self, id: &str, build: u32) -> bool {
        let from = self.fits.partition_point(|f| f.id.as_str() < id);
        self.fits[from..].iter().take_while(|f| f.id == id).any(|f| (f.from..f.until).contains(&build))
    }

    /// Whether this file belongs to the driver. Some are packed, and end in an underscore instead.
    pub fn owns(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        self.files.contains(&name) || name.strip_suffix('_').is_some_and(|start| self.files.iter().any(|f| f.len() == name.len() && f.starts_with(start)))
    }
}

/// A driver for these devices, with one file.
#[cfg(feature = "dev")]
pub fn sample(class: &str, maker: &str, date: &str, version: &str, ids: &[&str]) -> String {
    let ids: String = ids.iter().map(|id| format!("%Name% = Install, {id}\r\n")).collect();
    format!(
        "; A dummy\r\n[Version]\r\nSignature = \"$WINDOWS NT$\"\r\nClass = {class}\r\nProvider = %Maker%\r\nCatalogFile = dummy.cat\r\nDriverVer = {date},{version}\r\n\r\n[Manufacturer]\r\n%Maker% = Models, NTamd64, NTx86\r\n\r\n[Models.NTamd64]\r\n{ids}\r\n[Models.NTx86]\r\n%Name% = Install, PCI\\VEN_0000\r\n\r\n[SourceDisksFiles]\r\ndummy.sys = 1\r\n\r\n[Strings]\r\nMaker = \"{maker}\"\r\nName = \"A dummy; nothing more\"\r\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_a_driver_is_for() {
        let inf = parse(&sample("Net", "Intel", "3/7/2024", "23.40.0.4", &["PCI\\VEN_8086&DEV_a0f0&SUBSYS_00748086", "PCI\\VEN_8086&DEV_A0F0, PCI\\CC_0280 ; both"]));
        assert_eq!((inf.class.as_str(), inf.maker.as_str(), inf.date.as_str(), inf.version.as_str(), inf.signed), ("Net", "Intel", "2024-03-07", "23.40.0.4", true));
        assert_eq!(inf.fits.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["PCI\\CC_0280", "PCI\\VEN_8086&DEV_A0F0", "PCI\\VEN_8086&DEV_A0F0&SUBSYS_00748086"]);
        assert!(inf.owns("Dummy.sys") && inf.owns("dummy.cat") && inf.owns("dummy.sy_") && !inf.owns("crash.log"));

        // One for newer builds only, over two lines, in the letters Windows itself uses.
        let text = "[version]\nClass=Display\nProvider=\"A, B\"\nCatalogFile.NTamd64=a.cat\n[Manufacturer]\nA=A, \\\n NTamd64.10.0...22000, NTamd64.10.0...19041\n[A.NTamd64.10.0...22000]\nx=i,ID1\n\"y, z\"=i,ID2\n[A.NTamd64.10.0...19041]\nx=i,id1\n[SourceDisksFiles.x86]\nold.sys=1\n[SourceDisksFiles.amd64]\n\"new file.dll\"=1,sub\n";
        let bytes: Vec<u8> = [0xff, 0xfe].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        let inf = parse(&decode(&bytes));
        assert_eq!((inf.maker.as_str(), inf.fits.clone()), ("A, B", vec![Fit { id: "ID1".into(), from: 19041, until: ANY }, Fit { id: "ID2".into(), from: 22000, until: ANY }]));
        assert_eq!(inf.files.iter().collect::<Vec<_>>(), ["a.cat", "new file.dll"]);
        assert_eq!(parse("not an inf at all"), Inf::default());
        assert_eq!(parse("[Manufacturer]\nx\n[Version"), Inf::default());
    }

    #[test]
    fn takes_the_list_windows_takes() {
        let with = |aims: &[&str]| {
            let lists: String = aims.iter().enumerate().map(|(i, a)| format!("[M.{a}]\nx=i,ID{i},ALL\n")).collect();
            parse(&format!("[Manufacturer]\nA=M,{}\n{lists}", aims.join(",")))
        };
        let on = |inf: &Inf, build: u32| -> Vec<String> { ["ID0", "ID1", "ID2", "ID3"].into_iter().filter(|id| inf.fits(id, build)).map(str::to_owned).collect() };
        // Only the closest of the lists for different versions counts.
        let versions = with(&["NTamd64.6.1", "NTamd64.10.0", "NTamd64", "NTx86.10.0"]);
        assert_eq!(on(&versions, 19045), ["ID1"]);
        let builds = with(&["NTamd64.10.0...16299", "NTamd64.10.0", "NTamd64.10.0...22000"]);
        assert_eq!([10240, 19045, 26100].map(|b| on(&builds, b).join(" ")), ["ID1", "ID0", "ID2"]);
        assert_eq!(builds.fits.iter().filter(|f| f.id == "ALL").count(), 1, "one that's in all of them is there once");
        // Those for servers don't count, however they're written, and neither do other processors.
        assert_eq!(on(&with(&["NTamd64...0x02", "NTamd64...1", "NTamd64.10.0.3", "NTarm64.10.0"]), 19045), ["ID1"]);
        assert_eq!(on(&with(&["NTamd64.10.0.1..16299", "NTamd64.10.0"]), 19045), ["ID0"]);
        assert!(with(&["NTx86", "NTarm64"]).fits.is_empty());
    }
}
