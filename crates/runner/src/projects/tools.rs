//! Projects whose tool has a command for each thing to do: `mvn test`,
//! `zig build run`, `mix test`.

use super::Project;
use crate::config::{Action, RunConfig};

const RUN: Action = Action::Run;
const BUILD: Action = Action::Build;
const TEST: Action = Action::Test;

struct Tool {
    marker: &'static str,
    language: &'static str,
    /// The script a project brings along in place of the tool.
    wrapper: Option<&'static str>,
    commands: &'static [(&'static str, Action)],
    /// Commands for projects whose file contains a word.
    when: &'static [(&'static str, &'static str, Action)],
}

const fn tool(marker: &'static str, language: &'static str, commands: &'static [(&'static str, Action)]) -> Tool {
    Tool { marker, language, wrapper: None, commands, when: &[] }
}

const GRADLEW: Option<&str> = Some(if cfg!(windows) { "gradlew.bat" } else { "gradlew" });
const MAVENW: Option<&str> = Some(if cfg!(windows) { "mvnw.cmd" } else { "mvnw" });
const GRADLE: &[(&str, Action)] = &[("gradle build", BUILD), ("gradle test", TEST)];
const GRADLE_RUNS: &[(&str, &str, Action)] = &[("org.springframework.boot", "gradle bootRun", RUN), ("application", "gradle run", RUN)];

const TOOLS: &[Tool] = &[
    Tool {
        wrapper: MAVENW,
        when: &[("spring-boot-maven-plugin", "mvn spring-boot:run", RUN), ("exec-maven-plugin", "mvn compile exec:java", RUN)],
        ..tool("pom.xml", "Java", &[("mvn package", BUILD), ("mvn test", TEST)])
    },
    Tool { wrapper: GRADLEW, when: GRADLE_RUNS, ..tool("build.gradle", "Java", GRADLE) },
    Tool { wrapper: GRADLEW, when: GRADLE_RUNS, ..tool("build.gradle.kts", "Java", GRADLE) },
    tool("build.sbt", "Scala", &[("sbt run", RUN), ("sbt compile", BUILD), ("sbt test", TEST)]),
    tool("project.clj", "Clojure", &[("lein run", RUN), ("lein test", TEST)]),
    tool("build.zig", "Zig", &[("zig build run", RUN), ("zig build", BUILD), ("zig build test", TEST)]),
    tool("Package.swift", "Swift", &[("swift run", RUN), ("swift build", BUILD), ("swift test", TEST)]),
    Tool {
        when: &[("sdk: flutter", "flutter run", RUN), ("sdk: flutter", "flutter test", TEST)],
        ..tool("pubspec.yaml", "Dart", &[("dart run", RUN), ("dart test", TEST)])
    },
    tool("mix.exs", "Elixir", &[("mix run", RUN), ("mix compile", BUILD), ("mix test", TEST)]),
    tool("rebar.config", "Erlang", &[("rebar3 shell", RUN), ("rebar3 compile", BUILD), ("rebar3 eunit", TEST)]),
    tool("gleam.toml", "Gleam", &[("gleam run", RUN), ("gleam build", BUILD), ("gleam test", TEST)]),
    tool("stack.yaml", "Haskell", &[("stack run", RUN), ("stack build", BUILD), ("stack test", TEST)]),
    tool("*.cabal", "Haskell", &[("cabal run", RUN), ("cabal build", BUILD), ("cabal test", TEST)]),
    tool("dune-project", "OCaml", &[("dune build", BUILD), ("dune test", TEST)]),
    tool("shard.yml", "Crystal", &[("shards build", BUILD), ("crystal spec", TEST)]),
    tool("*.nimble", "Nim", &[("nimble run", RUN), ("nimble build", BUILD), ("nimble test", TEST)]),
    tool("dub.json", "D", &[("dub run", RUN), ("dub build", BUILD), ("dub test", TEST)]),
    tool("dub.sdl", "D", &[("dub run", RUN), ("dub build", BUILD), ("dub test", TEST)]),
    tool("Rakefile", "Ruby", &[("rake", RUN), ("rake test", TEST)]),
    tool("meson.build", "C / C++", &[("meson setup builddir", BUILD), ("meson compile -C builddir", BUILD), ("meson test -C builddir", TEST)]),
];

/// The files that give these projects away.
pub(super) const MARKERS: &[&str] = &{
    let mut markers = [""; TOOLS.len()];
    let mut at = 0;

    while at < TOOLS.len() {
        markers[at] = TOOLS[at].marker;
        at += 1;
    }

    markers
};

/// The configurations of the tool that the project's file belongs to.
pub(super) fn configs(project: &Project) -> Vec<RunConfig> {
    let name = aide_workspace::file_name_of(project.file);
    let is_for = |tool: &&Tool| tool.marker.strip_prefix('*').map_or(tool.marker == name, |ending| name.ends_with(ending));
    let Some(tool) = TOOLS.iter().find(is_for) else {
        return Vec::new();
    };
    let text = if tool.when.is_empty() { String::new() } else { project.text() };
    let special: Vec<(&str, Action)> = tool.when.iter().filter(|(word, _, _)| text.contains(word)).map(|(_, command, action)| (*command, *action)).collect();
    // A Flutter project is not run with Dart alone.
    let plain = tool.commands.iter().copied().filter(|(_, action)| special.iter().all(|(_, own)| own != action));
    let wrapper = tool.wrapper.and_then(|file| project.above(&[file]));
    let all: Vec<(&str, Action)> = special.iter().copied().chain(plain).collect();
    let offered = all.iter().filter(|(command, _)| wrapper.is_some() || command.split(' ').next().is_some_and(|program| project.is_installed(program)));

    offered
        .map(|(command, action)| {
            let mut config = project.command((tool.language, command, *action));

            if let Some(wrapper) = &wrapper {
                config.steps[0].program = wrapper.clone();
            }

            config
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::tests::listed;
    use super::*;

    #[test]
    fn a_tool_has_a_command_for_each_thing() {
        assert_eq!(
            listed(&[("/w/build.zig", "")], &["zig"]),
            ["zig build run: zig build run [/w]", "zig build: zig build [/w]", "zig build test: zig build test [/w]",]
        );
        assert!(listed(&[("/w/build.zig", "")], &["mix"]).is_empty());
        assert_eq!(listed(&[("/w/a.cabal", "")], &["cabal"])[0], "cabal run: cabal run [/w]");
    }

    #[test]
    fn the_projects_own_script_and_file_decide() {
        let wrapper = format!("/w/{}", GRADLEW.unwrap());
        let files = [("/w/build.gradle.kts", "plugins { application }"), (wrapper.as_str(), "")];
        let expected = [format!("gradle run: {wrapper} run [/w]"), format!("gradle build: {wrapper} build [/w]"), format!("gradle test: {wrapper} test [/w]")];
        assert_eq!(listed(&files, &[]), expected);
        let flutter = listed(&[("/w/pubspec.yaml", "dependencies:\n  flutter:\n    sdk: flutter\n")], &["dart", "flutter"]);
        assert_eq!(flutter, ["flutter run: flutter run [/w]", "flutter test: flutter test [/w]"]);
        assert_eq!(listed(&[("/w/pubspec.yaml", "name: x")], &["dart"])[0], "dart run: dart run [/w]");
    }
}
