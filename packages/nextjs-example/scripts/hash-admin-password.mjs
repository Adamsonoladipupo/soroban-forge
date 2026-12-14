// Prints the ADMIN_PASSWORD_HASH and a fresh ADMIN_SESSION_SECRET for Vercel.
// The password is read from the terminal without echoing, so it never lands in shell history.
import { randomBytes, scryptSync } from "node:crypto";
import { createInterface } from "node:readline";

function ask(question) {
  return new Promise((resolve) => {
    const rl = createInterface({ input: process.stdin, output: process.stdout, terminal: true });
    rl._writeToOutput = (text) => { if (text.includes(question)) process.stdout.write(text); };
    rl.question(question, (answer) => { rl.close(); process.stdout.write("\n"); resolve(answer); });
  });
}

const password = await ask("Admin password (16+ characters): ");
if (password.length < 16) {
  console.error("Use at least 16 characters.");
  process.exit(1);
}
if ((await ask("Type it again: ")) !== password) {
  console.error("The two passwords differ.");
  process.exit(1);
}
const salt = randomBytes(16);
const hash = scryptSync(password, salt, 32);
console.log(`\nADMIN_PASSWORD_HASH=scrypt:${salt.toString("base64url")}:${hash.toString("base64url")}`);
console.log(`ADMIN_SESSION_SECRET=${randomBytes(32).toString("base64url")}`);
