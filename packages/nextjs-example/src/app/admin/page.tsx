import type { Metadata } from "next";
import { adminConfig, isSignedIn } from "./server";
import Dashboard from "./dashboard";
import LoginForm from "./login-form";

export const metadata: Metadata = { title: "Admin · Soroban Forge", robots: { index: false, follow: false } };

export default async function AdminPage() {
  if (!adminConfig()) {
    return (
      <main className="site-container app-page">
        <h1 className="page-title">Admin</h1>
        <p className="page-sub">The admin area is not set up on this server. See docs/VERCEL-DEPLOYMENT.md.</p>
      </main>
    );
  }
  return (await isSignedIn()) ? <Dashboard /> : <LoginForm />;
}
