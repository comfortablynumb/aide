//! Language servers of the languages AIDE has no bundle for: which
//! programs serve each, how they start and what installs them. A file of
//! such a language is served by the first of them that is installed.

/// Something a package manager installs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Package {
    Npm(&'static str),
    /// A program written in Python, which is best kept apart.
    Pip(&'static str),
    Gem(&'static str),
    Cargo(&'static str),
    Go(&'static str),
    /// A tool of .NET.
    Net(&'static str),
    Brew(&'static str),
    /// The whole command of another installer.
    With(&'static str),
}

use Package::{Brew, Cargo, Gem, Go, Net, Npm, Pip, With};

impl Package {
    /// The commands that install it, the one to prefer first.
    pub fn commands(self) -> Vec<String> {
        let all = |starts: &[&str], name: &str| starts.iter().map(|start| format!("{start} {name}")).collect();

        match self {
            Npm(name) => all(&["npm install -g"], name),
            Pip(name) => all(&["uv tool install", "pipx install", "pip install", "pip3 install"], name),
            Gem(name) => all(&["gem install"], name),
            Cargo(name) => all(&["cargo install"], name),
            Go(name) => all(&["go install"], name),
            Net(name) => all(&["dotnet tool install --global"], name),
            Brew(name) => all(&["brew install"], name),
            With(command) => vec![command.to_string()],
        }
    }
}

/// A language server AIDE knows how to start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownServer {
    /// The languages it serves, by AIDE's names.
    pub languages: &'static [&'static str],
    /// The program and its arguments.
    pub command: &'static str,
    /// What installs it.
    pub packages: &'static [Package],
}

const fn server(languages: &'static [&'static str], command: &'static str, packages: &'static [Package]) -> KnownServer {
    KnownServer { languages, command, packages }
}

/// HTML, CSS and JSON come in one package.
const WEB: &[Package] = &[Npm("vscode-langservers-extracted")];
const SCRIPTS: &[&str] = &["javascript", "typescript"];

/// Every known server; of those of a language the first is the one to
/// prefer.
const SERVERS: &[KnownServer] = &[
    server(&["python"], "basedpyright-langserver --stdio", &[Pip("basedpyright")]),
    server(&["python"], "pyright-langserver --stdio", &[Npm("pyright")]),
    server(&["python"], "ty server", &[Pip("ty")]),
    server(&["python"], "pyrefly lsp", &[Pip("pyrefly")]),
    server(&["python"], "pylsp", &[Pip("python-lsp-server")]),
    server(&["python"], "jedi-language-server", &[Pip("jedi-language-server")]),
    server(SCRIPTS, "typescript-language-server --stdio", &[Npm("typescript-language-server typescript")]),
    server(SCRIPTS, "vtsls --stdio", &[Npm("@vtsls/language-server")]),
    server(&["html"], "vscode-html-language-server --stdio", WEB),
    server(&["css"], "vscode-css-language-server --stdio", WEB),
    server(&["json"], "vscode-json-language-server --stdio", WEB),
    server(&["svelte"], "svelteserver --stdio", &[Npm("svelte-language-server")]),
    server(&["java"], "jdtls", &[Brew("jdtls")]),
    server(&["kotlin"], "kotlin-lsp --stdio", &[]),
    server(&["kotlin"], "kotlin-language-server", &[Brew("kotlin-language-server")]),
    server(&["csharp"], "csharp-ls", &[Net("csharp-ls")]),
    server(&["csharp"], "OmniSharp --languageserver", &[]),
    server(&["fsharp"], "fsautocomplete", &[Net("fsautocomplete")]),
    server(&["ruby"], "ruby-lsp", &[Gem("ruby-lsp")]),
    server(&["ruby"], "solargraph stdio", &[Gem("solargraph")]),
    server(&["php"], "intelephense --stdio", &[Npm("intelephense")]),
    server(&["php"], "phpactor language-server", &[]),
    server(&["lua"], "lua-language-server", &[Brew("lua-language-server")]),
    server(&["swift"], "sourcekit-lsp", &[]),
    server(&["zig"], "zls", &[Brew("zls")]),
    server(&["dart"], "dart language-server --protocol=lsp", &[]),
    server(&["scala"], "metals", &[With("cs install metals"), Brew("metals")]),
    server(&["haskell"], "haskell-language-server-wrapper --lsp", &[With("ghcup install hls"), Brew("haskell-language-server")]),
    server(&["ocaml"], "ocamllsp", &[With("opam install ocaml-lsp-server")]),
    server(&["elixir"], "elixir-ls", &[Brew("elixir-ls")]),
    server(&["erlang"], "elp server", &[]),
    server(&["erlang"], "erlang_ls", &[]),
    server(&["gleam"], "gleam lsp", &[]),
    server(&["elm"], "elm-language-server", &[Npm("@elm-tooling/elm-language-server")]),
    server(&["clojure"], "clojure-lsp", &[Brew("clojure-lsp")]),
    server(&["nim"], "nimlangserver", &[]),
    server(&["crystal"], "crystalline --stdio", &[Brew("crystalline")]),
    server(&["d"], "serve-d", &[]),
    server(&["perl"], "perlnavigator --stdio", &[Npm("perlnavigator-server")]),
    server(&["solidity"], "nomicfoundation-solidity-language-server --stdio", &[Npm("@nomicfoundation/solidity-language-server")]),
    server(&["fortran"], "fortls", &[Pip("fortls")]),
    server(&["verilog"], "verible-verilog-ls", &[]),
    server(&["verilog"], "svls", &[Cargo("svls")]),
    server(&["vhdl"], "vhdl_ls", &[Cargo("vhdl_ls")]),
    server(&["nix"], "nil", &[]),
    server(&["nix"], "nixd", &[]),
    server(&["tcl"], "tclsp", &[]),
    server(&["awk"], "awk-language-server", &[Npm("awk-language-server")]),
    server(&["groovy"], "groovy-language-server", &[]),
    server(&["shell"], "bash-language-server start", &[Npm("bash-language-server")]),
    server(&["yaml"], "yaml-language-server --stdio", &[Npm("yaml-language-server")]),
    server(&["toml"], "taplo lsp stdio", &[Cargo("taplo-cli --locked --features lsp")]),
    server(&["xml"], "lemminx", &[]),
    server(&["dockerfile"], "docker-langserver --stdio", &[Npm("dockerfile-language-server-nodejs")]),
    server(&["terraform"], "terraform-ls serve", &[Brew("terraform-ls")]),
    server(&["cmake"], "neocmakelsp stdio", &[Cargo("neocmakelsp")]),
    server(&["cmake"], "cmake-language-server", &[Pip("cmake-language-server")]),
    server(&["protobuf"], "buf lsp serve --timeout 0", &[Brew("buf")]),
    server(&["graphql"], "graphql-lsp server -m stream", &[Npm("graphql-language-service-cli")]),
    server(&["sql"], "sqls", &[Go("github.com/sqls-server/sqls@latest")]),
];

impl KnownServer {
    pub fn program(&self) -> &'static str {
        self.command.split(' ').next().unwrap_or_default()
    }

    pub fn args(&self) -> Vec<String> {
        self.command.split(' ').skip(1).map(str::to_string).collect()
    }

    /// The commands that install it, the one to prefer first.
    pub fn installers(&self) -> Vec<String> {
        self.packages.iter().flat_map(|package| package.commands()).collect()
    }
}

/// The known server whose program is called `program`.
pub fn server_called(program: &str) -> Option<&'static KnownServer> {
    SERVERS.iter().find(|server| server.program() == program)
}

/// The servers of `language`, the one to prefer first.
pub fn known_servers(language: &str) -> impl Iterator<Item = &'static KnownServer> + '_ {
    SERVERS.iter().filter(move |server| server.languages.contains(&language))
}

/// What the protocol calls the language of a file: its `languageId`.
/// Some of AIDE's languages are several there, by extension.
pub fn language_id(language: &str, extension: &str) -> String {
    let id = match (language, extension) {
        ("javascript", "jsx") => "javascriptreact",
        ("typescript", "tsx") => "typescriptreact",
        ("css", "scss" | "less") => extension,
        ("json", "jsonc") => "jsonc",
        ("terraform", "tfvars") => "terraform-vars",
        ("ocaml", "mli") => "ocaml.interface",
        ("verilog", "sv" | "svh") => "systemverilog",
        ("ruby", "erb") => "erb",
        ("lisp", "el") => "elisp",
        ("lisp", "scm" | "ss") => "scheme",
        ("lisp", "rkt") => "racket",
        ("shell", "fish") => "fish",
        ("shell", _) => "shellscript",
        ("batch", _) => "bat",
        ("protobuf", _) => "proto",
        _ => language,
    };
    id.to_string()
}

/// Extensions of the files a server reads besides those of the language:
/// the project's own files, which say what belongs to it.
pub fn project_files(language: &str) -> Vec<String> {
    let extensions: &[&str] = match language {
        "python" => &["toml", "cfg", "ini", "json"],
        "javascript" | "typescript" | "svelte" | "elm" | "solidity" | "php" | "graphql" => &["json"],
        "java" | "kotlin" | "groovy" => &["xml", "gradle", "kts", "properties"],
        "csharp" | "fsharp" => &["csproj", "fsproj", "sln", "slnx", "props", "targets", "json"],
        "scala" => &["sbt"],
        "ruby" => &["lock", "gemspec"],
        "haskell" => &["cabal", "yaml"],
        "elixir" | "crystal" => &["lock", "yml"],
        "dart" | "protobuf" => &["yaml"],
        "gleam" | "nix" => &["toml", "lock"],
        _ => &[],
    };
    extensions.iter().map(|extension| extension.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_has_its_servers_in_order_of_preference() {
        let programs = |language: &str| known_servers(language).map(KnownServer::program).collect::<Vec<_>>();
        assert_eq!(programs("python")[..2], ["basedpyright-langserver", "pyright-langserver"]);
        assert_eq!(programs("javascript"), programs("typescript"), "one server for both");
        assert!(programs("rust").is_empty() && programs("").is_empty(), "the bundles bring their own");
        let toml = known_servers("toml").next().unwrap();
        assert_eq!((toml.program(), toml.args()), ("taplo", vec!["lsp".to_string(), "stdio".to_string()]));
        assert_eq!(server_called("pylsp").unwrap().installers()[..2], ["uv tool install python-lsp-server", "pipx install python-lsp-server"]);
        assert_eq!(server_called("metals").unwrap().installers(), ["cs install metals", "brew install metals"]);
    }

    #[test]
    fn the_table_names_languages_aide_knows() {
        for server in SERVERS {
            assert!(!server.command.is_empty() && !server.languages.is_empty());

            for language in server.languages {
                assert!(!aide_syntax::extensions_of(language).is_empty(), "{language} has no files");
            }
        }
    }

    #[test]
    fn the_protocol_has_names_of_its_own() {
        let id = |language: &str, extension: &str| language_id(language, extension);
        assert_eq!((id("typescript", "ts"), id("typescript", "tsx")), ("typescript".into(), "typescriptreact".into()));
        assert_eq!((id("css", "css"), id("css", "scss")), ("css".into(), "scss".into()));
        assert_eq!((id("shell", "sh"), id("python", "pyi")), ("shellscript".into(), "python".into()));
        assert!(project_files("python").contains(&"toml".to_string()) && project_files("zig").is_empty());
    }
}
