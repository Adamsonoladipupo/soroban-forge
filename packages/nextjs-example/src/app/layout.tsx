import type { Metadata } from "next";
import Link from "next/link";
import "./globals.css";

export const dynamic = "force-dynamic";

export const metadata: Metadata = {
  title: "Soroban Forge",
  description:
    "Escrow, vesting, subscriptions, royalties, a DAO and a multi-sig wallet for Stellar smart contracts, with a CLI and TypeScript clients.",
};

const REPO = "https://github.com/Meet-hybrid/soroban-forge";

export default function RootLayout({ children }: { children: React.ReactNode }) {
  return (
    <html lang="en">
      <body>
        <header className="site-header">
          <div className="site-container site-header-inner">
            <Link href="/" className="site-wordmark">
              Soroban Forge
            </Link>
            <nav className="site-nav" aria-label="Main">
              <Link href="/#contracts">Contracts</Link>
              <Link href="/#proof">Testnet proof</Link>
              <Link href="/escrow">Escrow demo</Link>
              <Link href="/vesting">Vesting</Link>
              <Link href="/multisig">Multi-sig</Link>
              <Link href="/subscriptions">Subscriptions</Link>
              <Link href="/issues">Issues</Link>
              <Link href="/admin">Admin</Link>
              <a href={REPO}>GitHub</a>
            </nav>
          </div>
        </header>
        {children}
        <footer className="site-footer">
          <div className="site-container site-footer-inner">
            <p>Not independently audited. Review the code before using it on mainnet.</p>
            <nav aria-label="Project">
              <a href={`${REPO}/blob/develop/SECURITY.md`}>Security</a>
              <a href={`${REPO}/blob/develop/CONTRIBUTING.md`}>Contributing</a>
              <a href={`${REPO}/blob/develop/CHANGELOG.md`}>Changelog</a>
              <a href={`${REPO}#license`}>MIT or Apache-2.0</a>
            </nav>
          </div>
        </footer>
      </body>
    </html>
  );
}
