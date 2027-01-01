//! Programs and tests of .NET projects, told from the project files.

use super::Project;
use crate::config::{Action, RunConfig};
use aide_process::CommandSpec;
use aide_workspace::file_name_of;

const NET: &str = ".NET";
/// What the file of a project that makes a program says.
const PROGRAMS: [&str; 4] = ["<OutputType>Exe", "<OutputType>WinExe", "Microsoft.NET.Sdk.Web", "Microsoft.NET.Sdk.Worker"];
const TESTS: [&str; 2] = ["Microsoft.NET.Test.Sdk", "<IsTestProject>true"];
/// Names the tests that passed, too.
const NAME_ALL: [&str; 2] = ["--logger", "console;verbosity=normal"];
/// What `global.json` says when tests are run in another way, which does
/// not know that option.
const OTHER_RUNNER: &str = "Microsoft.Testing.Platform";

fn dotnet(project: &Project, command: &str, action: Action) -> RunConfig {
    let file = file_name_of(project.file);
    let name = file.rsplit_once('.').map_or(file, |(name, _)| name);
    let step = CommandSpec::new("dotnet").args(command.split(' ')).args([file]);
    project.config((NET, &format!("dotnet {} {name}", command.split(' ').next().unwrap_or_default()), action), step)
}

fn test(project: &Project) -> RunConfig {
    let mut config = dotnet(project, "test", Action::Test);
    let choices = project.above(&["global.json"]).and_then(|file| (project.around.read)(&file)).unwrap_or_default();

    if let Some(step) = config.steps.last_mut().filter(|_| !choices.contains(OTHER_RUNNER)) {
        step.args.extend(NAME_ALL.map(str::to_string));
    }

    config
}

pub(super) fn solution_configs(project: &Project) -> Vec<RunConfig> {
    match project.is_installed("dotnet") {
        true => vec![dotnet(project, "build", Action::Build), test(project)],
        false => Vec::new(),
    }
}

pub(super) fn configs(project: &Project) -> Vec<RunConfig> {
    if !project.is_installed("dotnet") {
        return Vec::new();
    }

    let text = project.text();
    let says = |marks: &[&str]| marks.iter().any(|mark| text.contains(mark));

    match () {
        _ if says(&TESTS) => vec![test(project)],
        _ if says(&PROGRAMS) => vec![dotnet(project, "run --project", Action::Run), dotnet(project, "build", Action::Build)],
        _ => vec![dotnet(project, "build", Action::Build)],
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::listed;

    #[test]
    fn a_project_file_says_whether_it_runs_or_tests() {
        let files = [
            ("/w/Shop.sln", ""),
            ("/w/Shop/Shop.csproj", "<Project Sdk=\"Microsoft.NET.Sdk.Web\">"),
            ("/w/Shop.Tests/Shop.Tests.csproj", "<PackageReference Include=\"Microsoft.NET.Test.Sdk\" />"),
        ];
        let expected = [
            "dotnet build Shop: dotnet build Shop.sln [/w]",
            "dotnet test Shop: dotnet test Shop.sln --logger console;verbosity=normal [/w]",
            "dotnet run Shop (Shop): dotnet run --project Shop.csproj [/w/Shop]",
            "dotnet build Shop (Shop): dotnet build Shop.csproj [/w/Shop]",
            "dotnet test Shop.Tests (Shop.Tests): dotnet test Shop.Tests.csproj --logger console;verbosity=normal [/w/Shop.Tests]",
        ];
        assert_eq!(listed(&files, &["dotnet"]), expected);
        let other = [files[2], ("/w/global.json", r#"{"test":{"runner":"Microsoft.Testing.Platform"}}"#)];
        assert_eq!(listed(&other, &["dotnet"]), ["dotnet test Shop.Tests (Shop.Tests): dotnet test Shop.Tests.csproj [/w/Shop.Tests]"]);
        assert!(listed(&files, &["mvn"]).is_empty());
    }
}
