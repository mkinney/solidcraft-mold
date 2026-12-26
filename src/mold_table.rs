//! The mold maker's own tables for the Mold Base, as text pasted into the dialog: one with a row for
//! each size, one with the plate thicknesses in stock (a list under each column name). The column
//! names are the ones explained in #74. MoldCraft brings no sizes: they are the maker's.
//!
//! No host calls: read, checked and unit tested here.

/// The columns a sizes table may have, and the size of the base each one fills.
pub const COLUMNS: [(&str, &str); 9] = [
    ("Width", "mold_width"),
    ("Length", "mold_length"),
    ("X GP", "guide_pin_x"),
    ("Y GP", "guide_pin_y"),
    ("Pin 25", "guide_pin_dia"),
    ("UAS-X1", "screw_x1"),
    ("UAS-Y", "screw_y"),
    ("Stripper Plate", "stripper_plate"),
    ("Support Plate", "support_plate"),
];
/// Those of them that a table may have twice, or leave empty: the first one counts, and an empty
/// cell leaves the size to its field.
const PLATES: [&str; 2] = ["Stripper Plate", "Support Plate"];
const X2: &str = "UAS-X2";
const X3: &str = "UAS-X3";
/// Marks the end of a row, and is not read.
const END: &str = "End";

/// How many clamping screws there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screws {
    Four,
    Six,
    Eight,
}

impl Screws {
    pub fn count(self) -> usize {
        match self {
            Screws::Four => 4,
            Screws::Six => 6,
            Screws::Eight => 8,
        }
    }
}

/// A table: its column names, and its rows with as many cells.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    columns: Vec<String>,
    rows: Vec<Vec<String>>,
}

/// One row of a sizes table.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub sizes: Vec<(&'static str, f64)>,
    pub screws: Option<Screws>,
    /// What the row says and the base does not use.
    pub unused: Vec<String>,
}

/// The lines of the text, split into cells at tabs if the first line has any, else at semicolons,
/// upright bars or commas. A cell in double quotes may hold any of these.
fn lines(text: &str) -> (Vec<Vec<String>>, char) {
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let by = ['\t', ';', '|', ','].into_iter().find(|c| first.contains(*c)).unwrap_or(',');
    let (mut lines, mut line, mut cell, mut quoted) = (Vec::new(), Vec::new(), String::new(), false);
    for c in text.chars().chain(['\n']) {
        match c {
            '"' => quoted = !quoted,
            '\r' => {}
            '\n' => {
                line.push(std::mem::take(&mut cell));
                lines.push(std::mem::take(&mut line));
                quoted = false;
            }
            c if c == by && !quoted => line.push(std::mem::take(&mut cell)),
            c => cell.push(c),
        }
    }
    // Empty lines, and the rule under the names of a table copied from a web page or a chat.
    lines.retain(|l: &Vec<String>| !l.iter().all(|c| c.trim().is_empty()) && !l.iter().all(|c| !c.trim().is_empty() && c.trim().chars().all(|c| "-:".contains(c))));
    (lines, by)
}

/// A table that came as one line, because a one-line text box makes a space of each line break: its
/// last column, `End`, says where the rows end. `None` if it isn't one.
fn unfold(line: &[String], by: char) -> Option<Vec<Vec<String>>> {
    let ends = |cell: &str| cell.trim_start().split_once(char::is_whitespace).is_some_and(|(a, b)| a.eq_ignore_ascii_case(END) && !b.trim().is_empty());
    let last = line.iter().position(|c| ends(c))?;
    let (mut rows, mut row) = (Vec::new(), Vec::new());
    for cell in line {
        if row.len() < last {
            row.push(cell.clone());
        } else {
            // An empty End cell leaves only the space before the next name. Between bars every cell
            // has a space in front, so there it says nothing.
            let cell = if rows.is_empty() || by == '|' { cell.trim_start() } else { cell };
            let (end, next) = cell.split_once(char::is_whitespace).unwrap_or((cell, ""));
            row.push(end.to_string());
            rows.push(std::mem::replace(&mut row, vec![next.to_string()]));
        }
    }
    if row.iter().any(|c| !c.trim().is_empty()) {
        rows.push(row);
    }
    Some(rows)
}

fn number(text: &str) -> Option<f64> {
    // A comma is a decimal comma where it does not split the cells.
    text.trim_end_matches("mm").trim_end().replace(',', ".").parse::<f64>().ok().filter(|x| x.is_finite())
}

impl Table {
    pub fn read(text: &str) -> Result<Table, String> {
        let (mut all, by) = lines(text);
        if let [line] = all.as_slice() {
            all = unfold(line, by).ok_or("there are column names but no rows under them. If the paste lost its line breaks, give the table a last column named End with a 1 in every row")?;
        }
        let mut all = all.into_iter().map(|l| l.iter().map(|c| c.trim().to_string()).collect::<Vec<_>>());
        let columns: Vec<String> = all.next().ok_or("the table is empty")?;
        let mut rows: Vec<Vec<String>> = Vec::new();
        for (i, mut row) in all.enumerate() {
            // A spreadsheet may leave out the empty cells at the end of a row, or add some.
            while row.len() > columns.len() && row.last().is_some_and(String::is_empty) {
                row.pop();
            }
            if row.len() > columns.len() {
                return Err(format!("row {} (`{}`) has {} cells and there are {} column names", i + 1, row[0], row.len(), columns.len()));
            }
            row.resize(columns.len(), String::new());
            rows.push(row);
        }
        if rows.is_empty() {
            return Err("there are column names but no rows under them".into());
        }
        Ok(Table { columns, rows })
    }

    /// The first column with this name.
    fn column(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|c| c.eq_ignore_ascii_case(name))
    }

    /// The column with the rows' names: `Size` or `Name`, else the first one.
    fn name_column(&self) -> usize {
        self.column("Size").or_else(|| self.column("Name")).unwrap_or(0)
    }

    /// The names of the rows of a sizes table, checked to be one: a name for each row, once.
    pub fn sizes(&self) -> Result<Vec<&str>, String> {
        let known = |c: &String| COLUMNS.iter().any(|k| k.0.eq_ignore_ascii_case(c));
        if !self.columns.iter().any(known) {
            return Err(format!("none of the column names is one this tool knows ({}): copy the table with the line of names above it", COLUMNS.map(|c| c.0).join(", ")));
        }
        let at = self.name_column();
        if known(&self.columns[at]) {
            return Err("there is no column with the names of the sizes: call it Size".into());
        }
        for (i, name) in self.columns.iter().enumerate() {
            let used = known(name) || name.eq_ignore_ascii_case(X2) || name.eq_ignore_ascii_case(X3);
            if used && !PLATES.iter().any(|p| p.eq_ignore_ascii_case(name)) && self.column(name) != Some(i) {
                return Err(format!("the column `{name}` is there twice: give one of them another name"));
            }
        }
        let names: Vec<&str> = self.rows.iter().map(|r| r[at].as_str()).collect();
        // The dialog's hook has little fuel, so no comparing of every name with every other.
        let mut seen = std::collections::BTreeSet::new();
        for (i, name) in names.iter().enumerate() {
            if name.is_empty() {
                return Err(format!("row {} has no name in the column `{}`", i + 1, self.columns[at]));
            }
            if !seen.insert(*name) {
                return Err(format!("the size `{name}` is there twice"));
            }
        }
        Ok(names)
    }

    /// The row with this name.
    pub fn size(&self, name: &str) -> Result<Row, String> {
        self.row(name, &self.sizes()?)
    }

    /// [`Table::size`], with the names that [`Table::sizes`] gave.
    pub fn row(&self, name: &str, names: &[&str]) -> Result<Row, String> {
        let row = names.iter().position(|n| n.eq_ignore_ascii_case(name.trim())).map(|i| &self.rows[i]).ok_or_else(|| {
            let more = if names.len() > 12 { ", ..." } else { "" };
            format!("the table has no size `{name}`. It has: {}{more}", names.iter().take(12).copied().collect::<Vec<_>>().join(", "))
        })?;
        let cell = |column: &str| self.column(column).map(|i| row[i].as_str()).filter(|c| !c.is_empty());
        let value = |column: &str| {
            cell(column).map(|c| number(c).ok_or_else(|| format!("size `{name}`: the cell under `{column}` is `{c}`, not a number in mm"))).transpose()
        };
        let mut out = Row { sizes: Vec::new(), screws: None, unused: Vec::new() };
        for (column, size) in COLUMNS {
            match value(column)? {
                // No plate of this kind for the size: 0 says the same as an empty cell.
                Some(x) if x == 0.0 && PLATES.contains(&column) => {}
                Some(x) => out.sizes.push((size, x)),
                None if self.column(column).is_some() && !PLATES.contains(&column) => {
                    return Err(format!("size `{name}`: the cell under `{column}` is empty"));
                }
                None => {}
            }
        }
        // The clamping screws (#74): an empty cell means none, 0 means in the middle.
        if self.column("UAS-X1").is_some() {
            let (x2, x3) = (value(X2)?, value(X3)?);
            out.screws = Some(match (x2, x3) {
                (None, None) => Screws::Four,
                (Some(0.0), Some(x3)) => {
                    out.sizes.extend([("screw_x2", 0.0), ("screw_x3", x3)]);
                    Screws::Six
                }
                (Some(0.0), None) => return Err(format!("size `{name}`: {X2} is 0 (a screw in the middle) but {X3} is empty. Leave both empty for 4 screws, or fill {X3} for 6")),
                (Some(x2), x3) => {
                    out.sizes.push(("screw_x2", x2));
                    if let Some(x3) = x3 {
                        out.unused.push(format!("{X3} = {x3} (8 screws stand at UAS-X1 and {X2}, on both sides)"));
                    }
                    Screws::Eight
                }
                (None, Some(_)) => return Err(format!("size `{name}`: {X3} has a value but {X2} is empty. Put 0 in {X2} for 6 screws, or leave both empty for 4")),
            });
        }
        let used = |c: &str| c.eq_ignore_ascii_case(END) || [X2, X3].iter().any(|x| x.eq_ignore_ascii_case(c)) || COLUMNS.iter().any(|k| k.0.eq_ignore_ascii_case(c));
        let mut others: Vec<&str> = self.columns.iter().enumerate().filter(|(i, c)| *i != self.name_column() && !c.is_empty() && !used(c)).map(|(_, c)| c.as_str()).collect();
        others.dedup();
        if !others.is_empty() {
            out.unused.push(format!("the columns {}", others.join(", ")));
        }
        Ok(out)
    }

    /// Checks that a table of thicknesses has a list for at least one of these columns.
    pub fn stock(&self, columns: &[&str]) -> Result<(), String> {
        if !columns.iter().any(|c| self.column(c).is_some()) {
            return Err(format!("none of the column names is one this tool knows: {}", columns.join(", ")));
        }
        for column in columns {
            self.thicknesses(column)?;
        }
        Ok(())
    }

    /// The thicknesses listed under a column, thinnest first, each once. Empty without the column.
    pub fn thicknesses(&self, column: &str) -> Result<Vec<f64>, String> {
        let Some(at) = self.column(column) else { return Ok(Vec::new()) };
        let mut out = Vec::new();
        for text in self.rows.iter().map(|r| &r[at]).filter(|c| !c.is_empty()) {
            out.push(number(text).filter(|x| *x > 0.0).ok_or_else(|| format!("under `{column}` there is `{text}`, not a thickness in mm"))?);
        }
        out.sort_by(f64::total_cmp);
        out.dedup();
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Every number here is made up.
    const SIZES: &str = "Size,Width,Length,X GP,Y GP,Pin 25,UAS-X1,UAS-X2,UAS-X3,UAS-Y,Stripper Plate,Support Plate,Stripper Plate,EP Width,End\n\
        Demo 4,210,250,103,83,17,63,,,87,21,33,21,120,1\n\
        Demo 6,230,310,133,93,19,97,0,-97,97,,0,,140,1\n\
        Demo 8,250,370,163,103,21,127,43,-127,107,23,37,23,160,1\n";
    const STOCK: &str = "A | X-1 | B | Riser | End\n-- | -- | -- | -- | --\n47 | 17 | 53 | 71 | 1\n39 | 23 | 41 | 83 | 1\n61 |   | 59 |   | 1\n";

    fn size(text: &str, name: &str) -> Row {
        Table::read(text).unwrap().size(name).unwrap()
    }

    fn why(text: &str, name: &str) -> String {
        Table::read(text).and_then(|t| t.size(name)).unwrap_err()
    }

    #[test]
    fn a_row_is_found_by_its_name() {
        let t = Table::read(SIZES).unwrap();
        assert_eq!(t.sizes().unwrap(), ["Demo 4", "Demo 6", "Demo 8"]);
        let r = t.size("demo 4").unwrap();
        assert_eq!(
            r.sizes,
            [("mold_width", 210.0), ("mold_length", 250.0), ("guide_pin_x", 103.0), ("guide_pin_y", 83.0), ("guide_pin_dia", 17.0), ("screw_x1", 63.0), ("screw_y", 87.0), ("stripper_plate", 21.0), ("support_plate", 33.0)]
        );
        assert_eq!(r.unused, ["the columns EP Width"]);
        assert!(t.size("Demo 5").unwrap_err().contains("no size `Demo 5`. It has: Demo 4, Demo 6, Demo 8"));
    }

    #[test]
    fn the_screw_columns_say_how_many_screws_there_are() {
        assert_eq!(size(SIZES, "Demo 4").screws, Some(Screws::Four));
        let six = size(SIZES, "Demo 6");
        assert_eq!(six.screws, Some(Screws::Six));
        assert!(six.sizes.contains(&("screw_x2", 0.0)) && six.sizes.contains(&("screw_x3", -97.0)));
        let eight = size(SIZES, "Demo 8");
        assert_eq!(eight.screws, Some(Screws::Eight));
        assert!(eight.sizes.contains(&("screw_x2", 43.0)) && !eight.sizes.iter().any(|s| s.0 == "screw_x3"));
        assert!(eight.unused[0].starts_with("UAS-X3 = -127"));
        // Neither is in the rule.
        assert!(why("Size,UAS-X1,UAS-X2,UAS-X3\na,63,0,", "a").contains("UAS-X3 is empty"));
        assert!(why("Size,UAS-X1,UAS-X2,UAS-X3\na,63,,-63", "a").contains("UAS-X2 is empty"));
        // A table without screws leaves them to the fields.
        assert_eq!(size("Size,Width\na,210", "a").screws, None);
    }

    #[test]
    fn an_empty_plate_cell_leaves_the_plate_to_its_field() {
        assert!(!size(SIZES, "Demo 6").sizes.iter().any(|s| s.0.ends_with("_plate")));
        assert!(why("Size,Width,Length\na,,250", "a").contains("the cell under `Width` is empty"));
    }

    #[test]
    fn a_table_reads_the_same_from_a_spreadsheet_a_file_or_one_long_line() {
        let meant = Table::read(SIZES).unwrap();
        assert_eq!(Table::read(&SIZES.replace(',', "\t").replace('\n', "\r\n")).unwrap(), meant);
        assert_eq!(Table::read(&SIZES.replace(',', ";")).unwrap(), meant);
        // What a one-line text box makes of a paste.
        assert_eq!(Table::read(&SIZES.replace('\n', " ")).unwrap(), meant);
        assert_eq!(Table::read(&SIZES.replace(',', "\t").replace('\n', "  ")).unwrap(), meant);
        assert_eq!(Table::read(&STOCK.lines().filter(|l| !l.starts_with('-')).collect::<Vec<_>>().join(" ")).unwrap(), Table::read(STOCK).unwrap());
        // Without the End column the rows can't be told apart.
        assert!(Table::read("Size,Width a,210 b,230").unwrap_err().contains("last column named End"));
        // A quoted cell may hold commas, and a decimal comma is one where commas don't split.
        assert_eq!(size("Size,EPX Screws,Width\na,\"31, 47\",210.5", "a").sizes, [("mold_width", 210.5)]);
        assert_eq!(size("Size;Width\na;210,5 mm", "a").sizes, [("mold_width", 210.5)]);
        // The names' column may be called anything if it is the first.
        assert_eq!(size("Base,Width\n2 x 3,210", "2 x 3").sizes.len(), 1);
    }

    #[test]
    fn a_table_that_cannot_be_read_says_what_is_wrong() {
        assert!(why(&SIZES.replace("103", "1o3"), "Demo 4").contains("size `Demo 4`: the cell under `X GP` is `1o3`"));
        assert!(why("Size,Width\na,210,7", "a").contains("row 1 (`a`) has 3 cells and there are 2"));
        assert!(why("Size,Width,Width\na,210,230", "a").contains("`Width` is there twice"));
        assert!(why("Size,Width\na,210\na,230", "a").contains("the size `a` is there twice"));
        assert!(why("Size,Width\n,210", "a").contains("row 1 has no name"));
        assert!(why("Width,Length\n210,250", "a").contains("call it Size"));
        assert!(why("a,210\nb,230", "a").contains("none of the column names"));
        assert!(why(" \n", "a").contains("empty"));
    }

    #[test]
    fn thicknesses_come_sorted_from_their_column() {
        let t = Table::read(STOCK).unwrap();
        t.stock(&["A", "B", "Riser", "X-1"]).unwrap();
        assert_eq!(t.thicknesses("A").unwrap(), [39.0, 47.0, 61.0]);
        assert_eq!(t.thicknesses("Riser").unwrap(), [71.0, 83.0]);
        assert!(t.thicknesses("C").unwrap().is_empty());
        assert!(t.stock(&["C"]).unwrap_err().contains("none of the column names"));
        assert!(Table::read("A,B\n39,-1").unwrap().stock(&["A", "B"]).unwrap_err().contains("under `B` there is `-1`"));
    }
}
