// SPDX-License-Identifier: GPL-3.0-or-later

import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import sample from "../../../../tests/data/api/system-recovery.json";
import {
  isRecoveryList,
  type RecoveryApi,
  type RecoveryList,
} from "../../api/recovery";
import { PermissionsProvider } from "../../app/permissions";
import { accessibilityViolations } from "../../test/axe";
import { TestProviders } from "../../test/providers";
import { RecoveryNotice } from "./RecoveryNotice";

const SAMPLE = sample as RecoveryList;
const EMPTY: RecoveryList = { reports: [] };

function services(
  lists: RecoveryList[],
  acknowledge = vi.fn(() => Promise.resolve(null)),
): RecoveryApi {
  let call = 0;
  return {
    getRecovery: () => {
      const list = lists[Math.min(call, lists.length - 1)] ?? EMPTY;
      call += 1;
      return Promise.resolve(list);
    },
    acknowledgeRecovery: acknowledge,
  };
}

function renderNotice(
  api: RecoveryApi,
  granted?: ReadonlySet<string>,
  language?: "en" | "pt-BR",
) {
  const notice = <RecoveryNotice services={api} />;
  return render(
    <TestProviders language={language}>
      {granted === undefined ? (
        notice
      ) : (
        <PermissionsProvider granted={granted}>{notice}</PermissionsProvider>
      )}
    </TestProviders>,
  );
}

describe("RecoveryNotice", () => {
  it("reads the sample of the API", () => {
    expect(isRecoveryList(sample)).toBe(true);
    expect(isRecoveryList({ reports: [{ id: 1 }] })).toBe(false);
  });

  it("shows nothing after a clean start", async () => {
    const getRecovery = vi.fn(() => Promise.resolve(EMPTY));
    const { container } = renderNotice({
      getRecovery,
      acknowledgeRecovery: vi.fn(),
    });
    await waitFor(() => {
      expect(getRecovery).toHaveBeenCalled();
    });
    expect(container.querySelector(".recovery-notice")).toBeNull();
    expect(
      screen.queryByText("The previous run ended unexpectedly"),
    ).toBeNull();
  });

  it("summarises the report, shows its details and acknowledges it", async () => {
    const acknowledge = vi.fn(() => Promise.resolve(null));
    renderNotice(services([SAMPLE, EMPTY], acknowledge));
    expect(
      await screen.findByText("The previous run ended unexpectedly"),
    ).toBeInTheDocument();
    const notice = screen.getByRole("region", {
      name: "The previous run ended unexpectedly",
    });
    expect(notice).toHaveTextContent("Something needs your attention.");
    expect(notice).toHaveTextContent(
      "Files handled: 1. States restored: 0 of 1.",
    );
    const details = screen.getByRole("button", { name: "Show the details" });
    expect(details).toHaveAttribute("aria-expanded", "false");
    fireEvent.click(details);
    expect(
      screen.getByRole("button", { name: "Hide the details" }),
    ).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByText("Recovery report")).toBeInTheDocument();
    expect(
      screen.getByText("Not resumed: 4 unexpected shutdowns in 30 minutes."),
    ).toBeInTheDocument();
    expect(screen.getByText(/problems remain/)).toBeInTheDocument();
    expect(screen.getByText(/temporary file removed/)).toBeInTheDocument();
    expect(
      screen.getByText(/not restored: repeated unexpected shutdowns/),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Acknowledge" }));
    await waitFor(() => {
      expect(
        screen.queryByText("The previous run ended unexpectedly"),
      ).toBeNull();
    });
    expect(acknowledge).toHaveBeenCalledWith(SAMPLE.reports[0]?.id);
  });

  it("keeps the report and says why when the acknowledgement fails", async () => {
    const acknowledge = vi.fn(() => Promise.reject(new Error("refused")));
    renderNotice(services([SAMPLE], acknowledge));
    fireEvent.click(await screen.findByRole("button", { name: "Acknowledge" }));
    await waitFor(() => {
      expect(acknowledge).toHaveBeenCalled();
    });
    expect(
      screen.getByText("The previous run ended unexpectedly"),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Acknowledge" })).toBeEnabled();
  });

  it("offers the acknowledgement only to who may operate the station", async () => {
    renderNotice(services([SAMPLE]), new Set(["dashboard.view"]));
    expect(
      await screen.findByText("The previous run ended unexpectedly"),
    ).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Acknowledge" })).toBeNull();
  });

  it("is translated into Brazilian Portuguese", async () => {
    renderNotice(services([SAMPLE]), undefined, "pt-BR");
    expect(
      await screen.findByText(
        "A execução anterior terminou de forma inesperada",
      ),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Confirmar ciência" }),
    ).toBeInTheDocument();
  });

  it("is accessible with its details open in both themes", async () => {
    for (const theme of ["light", "dark"] as const) {
      document.documentElement.dataset.theme = theme;
      const { unmount } = renderNotice(services([SAMPLE]));
      fireEvent.click(
        await screen.findByRole("button", { name: "Show the details" }),
      );
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
      unmount();
    }
    delete document.documentElement.dataset.theme;
  });
});
