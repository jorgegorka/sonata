import type { DeliveryPublication } from "./api";

/** The address of a delivery's pull request that Sonata may open in the user's browser: only an `https:` address, without
 * a user or password, on the host and port of the forge repository Sonata recorded (`repository` is `host/owner/repo`,
 * the host in lower case, with a port other than 443 when the remote's https address names one). Null for any other:
 * the UI shows it as plain text. */
export function forgeLink(url: string | null, repository: string): string | null {
  const host = repository.split("/")[0];
  if (!url || !host) return null;
  let address: URL;
  try { address = new URL(url); } catch { return null; }
  const plain = address.protocol === "https:" && !address.username && !address.password;
  return plain && address.host === host.toLowerCase() ? address.href : null;
}

/** Of two records of one delivery's pull request, the one Sonata wrote last; `a` when they were written together. */
export function newest(a: DeliveryPublication | null, b: DeliveryPublication | null): DeliveryPublication | null {
  if (!a || !b) return a ?? b;
  return b.updated_at > a.updated_at ? b : a;
}
