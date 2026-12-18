use crate::cli::{RoyaltiesArgs, RoyaltiesCommand, RoyaltiesQuoteArgs};
use crate::commands::process::{ensure_success, CommandOutput};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value as JsonValue;
use std::fmt::Write as _;
use std::io;
use std::process::Command;

/// Read-only breakdown of a sale's payout.
#[derive(Debug, Clone, PartialEq, Eq)]
struct QuoteBreakdown {
    gross: i128,
    recipients: Vec<(String, i128)>,
    royalty_amount: i128,
    seller_net: i128,
    rounding_residue: i128,
}

pub fn run(args: RoyaltiesArgs) -> Result<()> {
    match args.command {
        RoyaltiesCommand::Quote(args) => {
            let rendered = quote_with(&args, |command| {
                command.output().map(CommandOutput::from_output)
            })?;
            print!("{rendered}");
        }
    }
    Ok(())
}

/// Run the read-only quote simulation through an injected command runner.
///
/// Production passes [`Command::output`]; tests pass a closure returning a
/// recorded `stellar contract invoke --send no` response.
fn quote_with<F>(args: &RoyaltiesQuoteArgs, execute: F) -> Result<String>
where
    F: FnOnce(&mut Command) -> io::Result<CommandOutput>,
{
    let mut command = quote_command(args)?;
    let output = execute(&mut command).context("failed to run stellar contract invoke")?;
    ensure_success("royalty quote", &output)?;
    let breakdown = parse_preview(&output.stdout)?;
    Ok(format_breakdown(&breakdown))
}

fn quote_command(args: &RoyaltiesQuoteArgs) -> Result<Command> {
    let network = crate::network_profiles::resolve_network(
        args.network.as_deref(),
        args.network_profile.as_deref(),
        args.rpc_url.as_deref(),
        args.network_passphrase.as_deref(),
    )?;
    let mut command = Command::new("stellar");
    command
        .arg("contract")
        .arg("invoke")
        .arg("--id")
        .arg(&args.collection)
        .arg("--send")
        .arg("no")
        .arg("--source-account")
        .arg(&args.source_account)
        .arg("--network")
        .arg(&network.name);
    if let Some(rpc_url) = network.rpc_url {
        command.arg("--rpc-url").arg(rpc_url);
    }
    if let Some(passphrase) = network.network_passphrase {
        command.arg("--network-passphrase").arg(passphrase);
    }
    command
        .arg("--")
        .arg("preview_settlement")
        .arg("--collection")
        .arg(&args.collection)
        .arg("--amount")
        .arg(args.amount.to_string());
    Ok(command)
}

fn parse_preview(stdout: &str) -> Result<QuoteBreakdown> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        bail!("stellar returned an empty royalty quote response");
    }
    let value: JsonValue = serde_json::from_str(trimmed)
        .context("stellar royalty quote response is not valid JSON")?;
    let object = value
        .as_object()
        .ok_or_else(|| anyhow!("stellar royalty quote response must be a JSON object"))?;
    let gross = required_amount(object, "gross")?;
    let royalty_amount = required_amount(object, "royalty_amount")?;
    let seller_net = required_amount(object, "seller_net")?;
    let rounding_residue = match object.get("rounding_residue") {
        Some(value) => amount_value(value, "rounding_residue")?,
        None => 0,
    };
    let recipients_value = object
        .get("recipients")
        .ok_or_else(|| anyhow!("stellar royalty quote response is missing 'recipients'"))?;
    let entries = recipients_value.as_array().ok_or_else(|| {
        anyhow!("stellar royalty quote response field 'recipients' must be an array")
    })?;
    let mut recipients = Vec::with_capacity(entries.len());
    for entry in entries {
        let pair = entry.as_array().ok_or_else(|| {
            anyhow!("stellar royalty quote recipient entry must be a two-item array")
        })?;
        if pair.len() != 2 {
            bail!("stellar royalty quote recipient entry must be a two-item array");
        }
        let address = pair[0]
            .as_str()
            .filter(|address| !address.is_empty())
            .ok_or_else(|| anyhow!("stellar royalty quote recipient address must be a string"))?;
        let share = amount_value(&pair[1], "recipients share")?;
        recipients.push((address.to_owned(), share));
    }
    Ok(QuoteBreakdown {
        gross,
        recipients,
        royalty_amount,
        seller_net,
        rounding_residue,
    })
}

fn required_amount(object: &serde_json::Map<String, JsonValue>, field: &str) -> Result<i128> {
    let value = object
        .get(field)
        .ok_or_else(|| anyhow!("stellar royalty quote response is missing '{field}'"))?;
    amount_value(value, field)
}

fn amount_value(value: &JsonValue, field: &str) -> Result<i128> {
    match value {
        JsonValue::String(text) => text
            .parse::<i128>()
            .with_context(|| format!("invalid amount '{text}' in royalty quote field '{field}'")),
        JsonValue::Number(number) => number
            .as_i64()
            .map(i128::from)
            .or_else(|| number.as_u64().map(i128::from))
            .ok_or_else(|| anyhow!("invalid numeric amount in royalty quote field '{field}'")),
        _ => bail!("invalid amount in royalty quote field '{field}'"),
    }
}

fn format_breakdown(breakdown: &QuoteBreakdown) -> String {
    let mut output = String::new();
    let _ = writeln!(output, "Sale amount: {}", breakdown.gross);
    if breakdown.recipients.is_empty() {
        let _ = writeln!(output, "Recipient shares: none");
    } else {
        let _ = writeln!(output, "Recipient shares:");
        for (recipient, share) in &breakdown.recipients {
            let _ = writeln!(output, "  {recipient}: {share}");
        }
    }
    let _ = writeln!(output, "Royalty total: {}", breakdown.royalty_amount);
    let _ = writeln!(output, "Seller share: {}", breakdown.seller_net);
    let _ = writeln!(output, "Rounding residue: {}", breakdown.rounding_residue);
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    const MULTI_RECIPIENT_FIXTURE: &str =
        include_str!("../../fixtures/royalties/quote-multi-recipient.json");
    const ZERO_ROYALTY_FIXTURE: &str =
        include_str!("../../fixtures/royalties/quote-zero-royalty.json");

    fn args() -> RoyaltiesQuoteArgs {
        RoyaltiesQuoteArgs {
            collection: "CCOLLECTION".to_owned(),
            amount: 1_000,
            network: Some("testnet".to_owned()),
            network_profile: None,
            rpc_url: None,
            network_passphrase: None,
            source_account: "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF".to_owned(),
        }
    }

    #[test]
    fn quote_command_is_send_no_read_only_simulation() {
        let command = quote_command(&args()).unwrap();
        let argv: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(argv[0], "contract");
        assert_eq!(argv[1], "invoke");
        assert!(argv.windows(2).any(|pair| pair == ["--id", "CCOLLECTION"]));
        assert!(argv.windows(2).any(|pair| pair == ["--send", "no"]));
        assert!(argv.windows(2).any(|pair| pair == ["--network", "testnet"]));
        assert!(argv
            .windows(2)
            .any(|pair| pair == ["--", "preview_settlement"]));
        assert!(argv
            .windows(2)
            .any(|pair| pair == ["--collection", "CCOLLECTION"]));
        assert!(argv.windows(2).any(|pair| pair == ["--amount", "1000"]));
        assert!(!argv.iter().any(|arg| arg == "--source"));
    }

    #[test]
    fn quote_with_formats_recorded_multi_recipient_fixture_response() {
        let rendered = quote_with(&args(), |_| {
            Ok(CommandOutput::new(true, MULTI_RECIPIENT_FIXTURE, ""))
        })
        .unwrap();
        assert_eq!(
            rendered,
            "Sale amount: 1000\n\
             Recipient shares:\n\
             \x20 GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF: 33\n\
             \x20 CA3D5KRYM6CB7OWQ6TWYRR3Z4T7GNZLKERYNZGGA5SOAOPIFY6YQGAXE: 34\n\
             Royalty total: 67\n\
             Seller share: 933\n\
             Rounding residue: 0\n"
        );
    }

    #[test]
    fn quote_with_formats_recorded_zero_royalty_fixture_response() {
        let rendered = quote_with(&args(), |_| {
            Ok(CommandOutput::new(true, ZERO_ROYALTY_FIXTURE, ""))
        })
        .unwrap();
        assert_eq!(
            rendered,
            "Sale amount: 1\n\
             Recipient shares:\n\
             \x20 GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF: 0\n\
             Royalty total: 0\n\
             Seller share: 1\n\
             Rounding residue: 0\n"
        );
    }

    #[test]
    fn failed_simulation_returns_contextual_error() {
        let error = quote_with(&args(), |_| {
            Ok(CommandOutput::new(
                false,
                "",
                "error: contract invocation reverted",
            ))
        })
        .unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("royalty quote failed"));
        assert!(message.contains("reverted"));
    }

    #[test]
    fn malformed_response_is_an_error() {
        let error =
            quote_with(&args(), |_| Ok(CommandOutput::new(true, "not json", ""))).unwrap_err();
        assert!(format!("{error:#}").contains("not valid JSON"));
    }

    #[test]
    fn missing_response_fields_are_reported() {
        let error = quote_with(&args(), |_| {
            Ok(CommandOutput::new(true, "{\"gross\":\"1000\"}", ""))
        })
        .unwrap_err();
        assert!(format!("{error:#}").contains("missing 'royalty_amount'"));
    }
}
