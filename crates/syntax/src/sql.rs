//! Highlighting for SQL, line by line like the data formats: keywords,
//! types, functions, strings, numbers, parameters and comments. The
//! dialect decides the extra keywords and types, how names are quoted
//! and what starts a comment.

use crate::lexical::LexSpan;

/// The SQL a file is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SqlDialect {
    #[default]
    Standard,
    PostgreSql,
    MySql,
    Sqlite,
    SqlServer,
}

const KEYWORDS: &[&str] = &[
    "ADD",
    "ALL",
    "ALTER",
    "AND",
    "ANY",
    "AS",
    "ASC",
    "BEGIN",
    "BETWEEN",
    "BY",
    "CASCADE",
    "CASE",
    "CAST",
    "CHECK",
    "COLUMN",
    "COMMIT",
    "CONSTRAINT",
    "CREATE",
    "CROSS",
    "CURRENT",
    "DATABASE",
    "DEFAULT",
    "DELETE",
    "DESC",
    "DISTINCT",
    "DROP",
    "ELSE",
    "END",
    "EXCEPT",
    "EXISTS",
    "FETCH",
    "FIRST",
    "FOLLOWING",
    "FOR",
    "FOREIGN",
    "FROM",
    "FULL",
    "FUNCTION",
    "GRANT",
    "GROUP",
    "HAVING",
    "IF",
    "IN",
    "INDEX",
    "INNER",
    "INSERT",
    "INTERSECT",
    "INTO",
    "IS",
    "JOIN",
    "KEY",
    "LAST",
    "LEFT",
    "LIKE",
    "LIMIT",
    "NATURAL",
    "NEXT",
    "NO",
    "NOT",
    "NULLS",
    "OF",
    "OFFSET",
    "ON",
    "ONLY",
    "OR",
    "ORDER",
    "OUTER",
    "OVER",
    "PARTITION",
    "PRECEDING",
    "PRIMARY",
    "PROCEDURE",
    "RANGE",
    "RECURSIVE",
    "REFERENCES",
    "RENAME",
    "RESTRICT",
    "RETURN",
    "RETURNS",
    "REVOKE",
    "RIGHT",
    "ROLLBACK",
    "ROW",
    "ROWS",
    "SAVEPOINT",
    "SCHEMA",
    "SELECT",
    "SET",
    "TABLE",
    "THEN",
    "TO",
    "TRANSACTION",
    "TRIGGER",
    "TRUNCATE",
    "UNBOUNDED",
    "UNION",
    "UNIQUE",
    "UPDATE",
    "USING",
    "VALUES",
    "VIEW",
    "WHEN",
    "WHERE",
    "WINDOW",
    "WITH",
];
const TYPES: &[&str] = &[
    "BIGINT",
    "BINARY",
    "BLOB",
    "BOOLEAN",
    "CHAR",
    "CHARACTER",
    "DATE",
    "DECIMAL",
    "DOUBLE",
    "FLOAT",
    "INT",
    "INTEGER",
    "INTERVAL",
    "NUMERIC",
    "PRECISION",
    "REAL",
    "SMALLINT",
    "TEXT",
    "TIME",
    "TIMESTAMP",
    "VARBINARY",
    "VARCHAR",
    "VARYING",
    "ZONE",
];
const CONSTANTS: &[&str] = &["TRUE", "FALSE", "NULL", "UNKNOWN", "CURRENT_DATE", "CURRENT_TIME", "CURRENT_TIMESTAMP", "CURRENT_USER"];

const STANDARD_KEYWORDS: &[&str] = &[];
const STANDARD_TYPES: &[&str] = &[];
const POSTGRE_SQL_KEYWORDS: &[&str] = &[
    "FILTER",
    "ANALYZE",
    "CONCURRENTLY",
    "CONFLICT",
    "DO",
    "EXPLAIN",
    "EXTENSION",
    "ILIKE",
    "LANGUAGE",
    "LATERAL",
    "MATERIALIZED",
    "NOTHING",
    "OWNER",
    "RETURNING",
    "SEQUENCE",
    "SIMILAR",
    "TYPE",
    "VACUUM",
];
const POSTGRE_SQL_TYPES: &[&str] = &[
    "BIGSERIAL",
    "BOOL",
    "BYTEA",
    "CITEXT",
    "INET",
    "INT2",
    "INT4",
    "INT8",
    "JSON",
    "JSONB",
    "MONEY",
    "SERIAL",
    "SMALLSERIAL",
    "TIMESTAMPTZ",
    "TIMETZ",
    "TSVECTOR",
    "UUID",
    "XML",
];
const MY_SQL_KEYWORDS: &[&str] = &[
    "AUTO_INCREMENT",
    "CHANGE",
    "CHARSET",
    "COLLATE",
    "DELIMITER",
    "DUPLICATE",
    "ENGINE",
    "EXPLAIN",
    "IGNORE",
    "MODIFY",
    "REGEXP",
    "REPLACE",
    "SHOW",
    "STRAIGHT_JOIN",
    "UNSIGNED",
    "USE",
    "ZEROFILL",
];
const MY_SQL_TYPES: &[&str] =
    &["BIT", "DATETIME", "ENUM", "JSON", "LONGBLOB", "LONGTEXT", "MEDIUMBLOB", "MEDIUMINT", "MEDIUMTEXT", "TINYBLOB", "TINYINT", "TINYTEXT", "YEAR"];
const SQLITE_KEYWORDS: &[&str] = &[
    "ABORT",
    "ATTACH",
    "AUTOINCREMENT",
    "CONFLICT",
    "DETACH",
    "EXPLAIN",
    "FAIL",
    "GLOB",
    "IGNORE",
    "PRAGMA",
    "REINDEX",
    "REPLACE",
    "RETURNING",
    "STRICT",
    "VACUUM",
    "VIRTUAL",
    "WITHOUT",
];
const SQLITE_TYPES: &[&str] = &["ANY", "DATETIME"];
const SQL_SERVER_KEYWORDS: &[&str] = &[
    "CLUSTERED",
    "DECLARE",
    "EXEC",
    "EXECUTE",
    "GO",
    "IDENTITY",
    "MERGE",
    "NOCOUNT",
    "NOLOCK",
    "NONCLUSTERED",
    "OUTPUT",
    "PIVOT",
    "PRINT",
    "TOP",
    "TRY",
    "CATCH",
    "UNPIVOT",
    "USE",
    "WHILE",
];
const SQL_SERVER_TYPES: &[&str] = &[
    "BIT",
    "DATETIME",
    "DATETIME2",
    "DATETIMEOFFSET",
    "IMAGE",
    "MONEY",
    "NCHAR",
    "NTEXT",
    "NVARCHAR",
    "SMALLDATETIME",
    "SMALLMONEY",
    "TINYINT",
    "UNIQUEIDENTIFIER",
    "XML",
];

/// What a dialect adds to the SQL all of them share.
struct Extras {
    keywords: &'static [&'static str],
    types: &'static [&'static str],
    /// Characters that open a quoted name; `[` closes with `]`.
    name_quotes: &'static str,
    /// Whether `"` holds a string, not a name, and `\` escapes in strings.
    loose_strings: bool,
    /// Whether `#` starts a comment.
    hash_comment: bool,
}

impl SqlDialect {
    pub const ALL: [Self; 5] = [Self::Standard, Self::PostgreSql, Self::MySql, Self::Sqlite, Self::SqlServer];

    /// The name the dialect is stored by in the settings.
    pub fn id(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::PostgreSql => "postgresql",
            Self::MySql => "mysql",
            Self::Sqlite => "sqlite",
            Self::SqlServer => "sqlserver",
        }
    }

    /// The name the dialect is shown by.
    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "Standard SQL",
            Self::PostgreSql => "PostgreSQL",
            Self::MySql => "MySQL / MariaDB",
            Self::Sqlite => "SQLite",
            Self::SqlServer => "SQL Server",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|dialect| dialect.id() == id.trim().to_ascii_lowercase())
    }

    /// The dialect a file extension stands for, when it names one.
    pub fn for_extension(extension: &str) -> Option<Self> {
        match extension {
            "pgsql" | "psql" => Some(Self::PostgreSql),
            "mysql" => Some(Self::MySql),
            "sqlite" => Some(Self::Sqlite),
            "tsql" => Some(Self::SqlServer),
            _ => None,
        }
    }

    fn extras(self) -> Extras {
        let (keywords, types, name_quotes) = match self {
            Self::Standard => (STANDARD_KEYWORDS, STANDARD_TYPES, "\""),
            Self::PostgreSql => (POSTGRE_SQL_KEYWORDS, POSTGRE_SQL_TYPES, "\""),
            Self::MySql => (MY_SQL_KEYWORDS, MY_SQL_TYPES, "`"),
            Self::Sqlite => (SQLITE_KEYWORDS, SQLITE_TYPES, "\"`["),
            Self::SqlServer => (SQL_SERVER_KEYWORDS, SQL_SERVER_TYPES, "\"["),
        };
        Extras { keywords, types, name_quotes, loose_strings: self == Self::MySql, hash_comment: self == Self::MySql }
    }
}

/// Whether a line that follows `line` starts inside a comment that
/// `open` and `close` delimit, when `line` itself started `inside` one
/// or not.
pub fn in_block_comment_after(line: &str, (open, close): (&str, &str), inside: bool) -> bool {
    match (line.rfind(open), line.rfind(close)) {
        (Some(open), Some(close)) => open > close,
        (Some(_), None) => true,
        (None, Some(_)) => false,
        (None, None) => inside,
    }
}

/// The coloured parts of `line`, which starts inside a `/* */` comment
/// when `in_comment` is set.
pub fn lex_sql_line(dialect: SqlDialect, line: &str, in_comment: bool) -> Vec<LexSpan> {
    let extras = dialect.extras();
    let mut spans = Vec::new();
    let mut at = 0;

    if in_comment {
        at = line.find("*/").map_or(line.len(), |close| close + 2);
        spans.push(LexSpan { range: 0..at, scope: "comment" });
    }

    while at < line.len() {
        let rest = &line[at..];
        let (length, scope) = token(&extras, rest);
        spans.extend(scope.map(|scope| LexSpan { range: at..at + length, scope }));
        at += length.max(1);

        while !line.is_char_boundary(at) {
            at += 1;
        }
    }

    spans
}

/// The length of the token that starts `rest`, and its scope if it has
/// a colour.
fn token(extras: &Extras, rest: &str) -> (usize, Option<&'static str>) {
    let first = rest.chars().next().unwrap_or(' ');

    match first {
        _ if rest.starts_with("--") || (extras.hash_comment && first == '#') => (rest.len(), Some("comment")),
        _ if rest.starts_with("/*") => (rest[2..].find("*/").map_or(rest.len(), |close| close + 4), Some("comment")),
        '\'' => (quoted_len(rest, '\'', extras.loose_strings), Some("string")),
        '"' if extras.loose_strings => (quoted_len(rest, '"', true), Some("string")),
        '[' if extras.name_quotes.contains('[') => bracket_name(rest),
        _ if extras.name_quotes.contains(first) => (quoted_len(rest, first, false), Some("property")),
        _ if rest.starts_with("::") => (2, None),
        '$' | ':' | '@' | '?' => parameter(rest, first),
        _ if first.is_ascii_digit() => (number_len(rest), Some("number")),
        _ if first.is_alphabetic() || first == '_' => word(extras, rest),
        _ => (first.len_utf8(), None),
    }
}

/// `[name]` of SQL Server and SQLite; a bracket with anything but a
/// name in it is left alone.
fn bracket_name(rest: &str) -> (usize, Option<&'static str>) {
    match rest.find(']') {
        Some(close) if close > 1 && rest[1..close].chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | ' ' | '.' | '-')) => (close + 1, Some("property")),
        _ => (1, None),
    }
}

/// Bytes of the quoted text that starts `rest`, its closing quote
/// included; a doubled quote, and with `backslash` an escaped one, stay
/// inside. The whole rest when it does not close on this line.
fn quoted_len(rest: &str, quote: char, backslash: bool) -> usize {
    let mut chars = rest.char_indices().skip(1).peekable();

    while let Some((index, c)) = chars.next() {
        match c {
            '\\' if backslash => {
                chars.next();
            }
            c if c == quote && chars.peek().is_some_and(|(_, next)| *next == quote) => {
                chars.next();
            }
            c if c == quote => return index + c.len_utf8(),
            _ => {}
        }
    }

    rest.len()
}

/// `$1`, `:name`, `@name`, `?`, and the `$tag$` that quotes a body in
/// PostgreSQL; `::` (a cast) is no parameter.
fn parameter(rest: &str, first: char) -> (usize, Option<&'static str>) {
    let name = rest[1..].chars().take_while(|c| c.is_alphanumeric() || *c == '_').map(char::len_utf8).sum::<usize>();
    let after = rest[1 + name..].chars().next();

    match first {
        '?' => (1, Some("variable.parameter")),
        '$' if after == Some('$') => (name + 2, Some("escape")),
        _ if name > 0 => (name + 1, Some("variable.parameter")),
        _ => (1, None),
    }
}

fn number_len(rest: &str) -> usize {
    let digits = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '_';
    rest.char_indices().find(|(_, c)| !digits(*c)).map_or(rest.len(), |(index, _)| index)
}

/// A bare word: a keyword, a type, a constant, or a function when a
/// parenthesis follows it at once (`count(`, not the `t (` of a table).
fn word(extras: &Extras, rest: &str) -> (usize, Option<&'static str>) {
    let length = rest.char_indices().find(|(_, c)| !(c.is_alphanumeric() || matches!(c, '_' | '$'))).map_or(rest.len(), |(index, _)| index);
    let upper = rest[..length].to_ascii_uppercase();
    let has = |words: &[&str]| words.contains(&upper.as_str());
    let scope = match () {
        _ if has(CONSTANTS) => Some("constant"),
        _ if has(KEYWORDS) || has(extras.keywords) => Some("keyword"),
        _ if has(TYPES) || has(extras.types) => Some("type.builtin"),
        _ if rest[length..].starts_with('(') => Some("function"),
        _ => None,
    };
    (length, scope)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MARKS: (&str, &str) = ("/*", "*/");

    fn parts(dialect: SqlDialect, line: &str) -> Vec<(&str, &'static str)> {
        lex_sql_line(dialect, line, false).into_iter().map(|span| (&line[span.range], span.scope)).collect()
    }

    #[test]
    fn keywords_types_functions_strings_and_numbers_are_told_apart() {
        let line = "select count(*), u.name from users u where u.age >= 18 and u.city = 'It''s' -- adults";
        let expected = [
            ("select", "keyword"),
            ("count", "function"),
            ("from", "keyword"),
            ("where", "keyword"),
            ("18", "number"),
            ("and", "keyword"),
            ("'It''s'", "string"),
            ("-- adults", "comment"),
        ];
        assert_eq!(parts(SqlDialect::Standard, line), expected);
        let table = "CREATE TABLE t (id INTEGER PRIMARY KEY, done BOOLEAN DEFAULT false, at TIMESTAMP)";
        let scopes: Vec<&str> = parts(SqlDialect::Standard, table).into_iter().map(|(_, scope)| scope).collect();
        assert_eq!(scopes, ["keyword", "keyword", "type.builtin", "keyword", "keyword", "type.builtin", "keyword", "constant", "type.builtin"]);
    }

    #[test]
    fn a_dialect_brings_its_own_words_quotes_and_comments() {
        let line = "insert into t (id) values ($1) returning id::uuid";
        assert!(!parts(SqlDialect::Standard, line).contains(&("returning", "keyword")));
        let postgres = parts(SqlDialect::PostgreSql, line);
        assert!(
            postgres.contains(&("returning", "keyword")) && postgres.contains(&("uuid", "type.builtin")) && postgres.contains(&("$1", "variable.parameter"))
        );
        assert_eq!(
            parts(SqlDialect::PostgreSql, "as $body$ select 1 $body$"),
            [("as", "keyword"), ("$body$", "escape"), ("select", "keyword"), ("1", "number"), ("$body$", "escape")]
        );

        let mysql = parts(SqlDialect::MySql, "select `order`, \"a\\\"b\" from t # note");
        assert_eq!(mysql, [("select", "keyword"), ("`order`", "property"), ("\"a\\\"b\"", "string"), ("from", "keyword"), ("# note", "comment")]);
        assert_eq!(parts(SqlDialect::Standard, "select \"order\" # 1")[1..], [("\"order\"", "property"), ("1", "number")]);
        let server = parts(SqlDialect::SqlServer, "select top 5 [user name] from t where id = @id and a[1] > 0");
        assert!(server.contains(&("top", "keyword")) && server.contains(&("[user name]", "property")) && server.contains(&("@id", "variable.parameter")));
        assert_eq!(SqlDialect::from_id(" PostgreSQL "), Some(SqlDialect::PostgreSql));
        assert_eq!((SqlDialect::for_extension("pgsql"), SqlDialect::for_extension("sql")), (Some(SqlDialect::PostgreSql), None));
    }

    #[test]
    fn a_comment_over_several_lines_is_followed_from_line_to_line() {
        assert_eq!(parts(SqlDialect::Standard, "select /* all */ 1"), [("select", "keyword"), ("/* all */", "comment"), ("1", "number")]);
        assert!(in_block_comment_after("select 1 /* the", MARKS, false) && !in_block_comment_after("rest */ from t", MARKS, true));
        assert!(in_block_comment_after("still inside", MARKS, true) && !in_block_comment_after("/* a */ select", MARKS, false));
        let inside: Vec<_> = lex_sql_line(SqlDialect::Standard, "rest */ from t", true).into_iter().map(|span| (span.range, span.scope)).collect();
        assert_eq!(inside, [(0..7, "comment"), (8..12, "keyword")]);
        assert_eq!(lex_sql_line(SqlDialect::Standard, "all of it", true).len(), 1);
        assert_eq!(parts(SqlDialect::Standard, "select 'añb' x, 'open"), [("select", "keyword"), ("'añb'", "string"), ("'open", "string")]);
    }
}
