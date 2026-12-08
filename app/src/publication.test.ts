import { describe, expect, it } from "vitest";
import type { DeliveryPublication } from "./api";
import { forgeLink, newest } from "./publication";

describe("a pull request's link", () => {
  const repository = "github.com/acme/shop";

  it("opens an https address on the forge's host that Sonata recorded", () => {
    expect(forgeLink("https://github.com/acme/shop/pull/7", repository)).toBe("https://github.com/acme/shop/pull/7");
    expect(forgeLink("https://GitHub.com/acme/shop/pull/7", repository)).toBe("https://github.com/acme/shop/pull/7");
    expect(forgeLink("https://gitlab.example.com/acme/shop/-/merge_requests/3", "gitlab.example.com/acme/shop"))
      .toBe("https://gitlab.example.com/acme/shop/-/merge_requests/3");
  });

  it("opens an address on the port the recorded repository names, and 443 is the same as no port", () => {
    const onPort = "gitlab.example.com:8443/acme/shop";
    expect(forgeLink("https://gitlab.example.com:8443/acme/shop/-/merge_requests/3", onPort))
      .toBe("https://gitlab.example.com:8443/acme/shop/-/merge_requests/3");
    expect(forgeLink("https://GitLab.example.com:8443/acme/shop/-/merge_requests/3", "GitLab.example.com:8443/acme/shop"))
      .toBe("https://gitlab.example.com:8443/acme/shop/-/merge_requests/3");
    expect(forgeLink("https://[2001:db8::1]:8443/acme/shop/pull/7", "[2001:db8::1]:8443/acme/shop"))
      .toBe("https://[2001:db8::1]:8443/acme/shop/pull/7");
    expect(forgeLink("https://github.com:443/acme/shop/pull/7", repository)).toBe("https://github.com/acme/shop/pull/7");
    for (const url of [
      "https://gitlab.example.com/acme/shop/-/merge_requests/3",
      "https://gitlab.example.com:443/acme/shop/-/merge_requests/3",
      "https://gitlab.example.com:9443/acme/shop/-/merge_requests/3",
      "http://gitlab.example.com:8443/acme/shop/-/merge_requests/3",
    ]) {
      expect(forgeLink(url, onPort), url).toBeNull();
    }
  });

  it("opens no other address", () => {
    for (const url of [
      "http://github.com/acme/shop/pull/7",
      "https://github.com.evil.test/acme/shop/pull/7",
      "https://evil.test/github.com/acme/shop/pull/7",
      "https://github.com:8443/acme/shop/pull/7",
      `https://${"someone"}@github.com/acme/shop/pull/7`,
      "javascript:alert(1)",
      "file:///etc/passwd",
      "github.com/acme/shop/pull/7",
      "not an address",
      "",
    ]) {
      expect(forgeLink(url, repository), url).toBeNull();
    }
    expect(forgeLink(null, repository)).toBeNull();
    expect(forgeLink("https://github.com/acme/shop/pull/7", "")).toBeNull();
  });
});

describe("the record a delivery's pull request shows", () => {
  const at = (updated_at: string, state: DeliveryPublication["state"]): DeliveryPublication => ({
    work_item_id: "d", project_id: "shop", forge: "github", repository: "github.com/acme/shop", remote: "origin",
    remote_url: "git@github.com:acme/shop.git", branch: "sonata/d", target: "main", head_sha: null, title: null,
    body_sha256: null, state, url: null, error: null, behind: false, created_at: "2026-12-06T10:00:00.000Z", updated_at,
  });

  it("is the one Sonata wrote last", () => {
    const older = at("2026-12-06T10:00:00.000Z", "failed"), newer = at("2026-12-06T10:05:00.000Z", "created");
    expect(newest(older, newer)).toBe(newer);
    expect(newest(newer, older)).toBe(newer);
    expect(newest(null, older)).toBe(older);
    expect(newest(older, null)).toBe(older);
    expect(newest(null, null)).toBeNull();
  });
});
