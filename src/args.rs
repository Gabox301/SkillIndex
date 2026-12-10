use clap::Parser;

/// CLI arguments — mirrors `parseArgs` in main.ts
/// Supports `-y/--yes --dry-run --clear-cache -a/--agent -v/--verbose -h/--help`
#[derive(Debug, Parser, Clone)]
#[command(
    name = "skillindex",
    version = env!("CARGO_PKG_VERSION"),
    about = "Instala las mejores skills de IA para tu proyecto",
    disable_help_flag = false
)]
pub struct Args {
    /// Omitir confirmación
    #[arg(short = 'y', long = "yes")]
    pub yes: bool,

    /// Mostrar qué se instalaría sin instalar
    #[arg(long = "dry-run")]
    pub dry_run: bool,

    /// Limpiar caché de skills descargadas
    #[arg(long = "clear-cache")]
    pub clear_cache: bool,

    /// Instalar solo para IDEs específicos (ej. cursor, claude-code)
    #[arg(short = 'a', long = "agent", value_name = "AGENT", num_args = 1..)]
    pub agent: Vec<String>,

    /// Instalar un set completo por id de tecnología/dominio
    /// (ej. gentleman-programming). Se combina con lo detectado.
    #[arg(short = 'd', long = "domain", value_name = "DOMAIN", num_args = 1..)]
    pub domain: Vec<String>,

    /// Mostrar traza de instalación y detalles de error
    #[arg(short = 'v', long = "verbose")]
    pub verbose: bool,

    /// Incluir combos de seguridad opcionales (SOC, Red Team, Cloud, Forensics)
    #[arg(long = "security")]
    pub security: bool,

    /// Instalación directa de una skill por su path (ej. virgiliojr94/book-to-skill/book-to-skill)
    #[arg(value_name = "SKILL")]
    pub skill: Option<String>,

    /// Directorio final de skills (ej. C:\Users\gortega\.agents\skills).
    /// Cuando se pasa, se ignora la detección/-a y el lock acompaña al dest.
    #[arg(long = "dest", value_name = "DIR")]
    pub dest: Option<std::path::PathBuf>,
}

impl Args {
    /// Parse from current process args (like Clap's `parse`)
    pub fn parse_from_env() -> Self {
        Self::parse()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    fn parse<I, T>(args: I) -> Args
    where
        I: IntoIterator<Item = T>,
        T: Into<std::ffi::OsString> + Clone,
    {
        Args::try_parse_from(args).expect("parse failed")
    }

    #[test]
    fn flags_scenario() {
        let args: Args = parse([
            "skillindex",
            "-y",
            "--dry-run",
            "-a",
            "cursor",
            "claude-code",
            "-v",
        ]);
        assert!(args.yes, "autoYes should be true");
        assert!(args.dry_run);
        assert_eq!(args.agent, vec!["cursor", "claude-code"]);
        assert!(args.verbose);
    }

    #[test]
    fn long_forms() {
        let args: Args = parse([
            "skillindex",
            "--yes",
            "--dry-run",
            "--agent",
            "cursor",
            "--verbose",
        ]);
        assert!(args.yes);
        assert!(args.dry_run);
        assert_eq!(args.agent, vec!["cursor"]);
        assert!(args.verbose);
    }

    #[test]
    fn clear_cache_flag() {
        let args: Args = parse(["skillindex", "--clear-cache"]);
        assert!(args.clear_cache);
        assert!(!args.yes);
        assert!(!args.dry_run);
    }

    #[test]
    fn agent_multiple_values_after_single_flag() {
        // `-a cursor claude-code` should collect both after one -a (num_args=1..)
        let args: Args = parse(["skillindex", "-a", "cursor", "claude-code"]);
        assert_eq!(args.agent, vec!["cursor", "claude-code"]);
    }

    #[test]
    fn agent_repeated_flag() {
        let args: Args = parse(["skillindex", "-a", "cursor", "-a", "claude-code"]);
        assert_eq!(args.agent, vec!["cursor", "claude-code"]);
    }

    #[test]
    fn agent_mixed_with_other_flags() {
        let args: Args = parse([
            "skillindex",
            "-a",
            "cursor",
            "claude-code",
            "-v",
            "--dry-run",
        ]);
        assert_eq!(args.agent, vec!["cursor", "claude-code"]);
        assert!(args.verbose);
        assert!(args.dry_run);
    }

    #[test]
    fn no_agents_empty_vec() {
        let args: Args = parse(["skillindex"]);
        assert!(args.agent.is_empty());
    }

    #[test]
    fn domain_long_multiple_and_short() {
        let a: Args = parse(["skillindex", "--domain", "gentleman-programming", "anydoc"]);
        assert_eq!(a.domain, vec!["gentleman-programming", "anydoc"]);
        let b: Args = parse(["skillindex", "-d", "anydoc"]);
        assert_eq!(b.domain, vec!["anydoc"]);
    }

    #[test]
    fn domain_defaults_empty() {
        let a: Args = parse(["skillindex"]);
        assert!(a.domain.is_empty());
    }

    #[test]
    fn dest_flag_long() {
        let args: Args = parse(["skillindex", "--dest", "/tmp/mis-skills"]);
        assert_eq!(
            args.dest,
            Some(std::path::PathBuf::from("/tmp/mis-skills"))
        );
    }

    #[test]
    fn dest_defaults_none() {
        let args: Args = parse(["skillindex"]);
        assert!(args.dest.is_none());
    }

    #[test]
    fn help_flag_generates_help() {
        let cmd: clap::Command = Args::command();
        let matches: Result<clap::ArgMatches, clap::error::Error> =
            cmd.try_get_matches_from(["skillindex", "--help"]);
        // Clap returns Err with DisplayHelp on --help
        assert!(matches.is_err());
        let err: clap::error::Error = matches.unwrap_err();
        assert_eq!(err.kind(), clap::error::ErrorKind::DisplayHelp);
    }

    #[test]
    fn short_help_flag() {
        let cmd: clap::Command = Args::command();
        let err: clap::error::Error = cmd.try_get_matches_from(["skillindex", "-h"]).unwrap_err();
        assert_eq!(err.kind(), clap::error::ErrorKind::DisplayHelp);
    }

    #[test]
    fn verbose_short_long() {
        let a: Args = parse(["skillindex", "-v"]);
        assert!(a.verbose);
        let b: Args = parse(["skillindex", "--verbose"]);
        assert!(b.verbose);
    }
}
