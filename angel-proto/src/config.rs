//! `.angel_*` config files, read the way `angelfireReadALine` + `SeparateKeyAndValue` do.
//!
//! - a line ends at `\n` or `\r`; `;` starts a comment;
//! - every byte <= 0x20 and every `"` is dropped, even inside values (`PA_JP  :1` -> `PA_JP:1`);
//! - the key is the text before the first `=`. The daemons dispatch on its first 4 bytes only.

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    pub entries: Vec<(String, String)>,
}

impl Config {
    pub fn parse(text: &[u8]) -> Self {
        let entries = text
            .split(|&c| c == b'\n' || c == b'\r')
            .filter_map(|line| {
                let line = line.split(|&c| c == b';').next().unwrap_or_default();
                let kept: Vec<u8> = line
                    .iter()
                    .copied()
                    .filter(|&c| c > 0x20 && c != b'"')
                    .collect();
                // The original leaves Value unset when there's no '='; we skip the line.
                let eq = kept.iter().position(|&c| c == b'=')?;
                let s = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
                Some((s(&kept[..eq]), s(&kept[eq + 1..])))
            })
            .collect();
        Self { entries }
    }

    pub fn get<'a>(&'a self, key: &'a str) -> Option<&'a str> {
        self.all(key).next()
    }

    /// Keys like `KICS` and `USER` may repeat.
    pub fn all<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.entries
            .iter()
            .filter(move |(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_like_the_original() {
        let cfg = Config::parse(
            b";; comment line\r\n\
              GSMA = 10.0.0.1\n\
              KICS =\t100:10.0.0.1:TOKEN_X:ON ; trailing comment\n\
              KICS =\t200:10.0.0.1:TOKEN_X:OFF\n\
              CLSE    =    AB_CD    :100\n\
              PASS = \"secret\"\n\
              no equals sign here\n\
              USER = name:pass:",
        );
        assert_eq!(cfg.get("GSMA"), Some("10.0.0.1"));
        assert_eq!(
            cfg.all("KICS").collect::<Vec<_>>(),
            ["100:10.0.0.1:TOKEN_X:ON", "200:10.0.0.1:TOKEN_X:OFF"]
        );
        assert_eq!(cfg.get("CLSE"), Some("AB_CD:100"));
        assert_eq!(cfg.get("PASS"), Some("secret"));
        assert_eq!(cfg.get("USER"), Some("name:pass:")); // last line without newline still counts
        assert_eq!(cfg.entries.len(), 6);
    }
}
