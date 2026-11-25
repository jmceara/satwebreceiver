// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { describe, expect, it, vi } from "vitest";

import { ApiClientError } from "../../api/errors";
import type { ProcessingEntry } from "../../api/processing";
import type { ProductDetail } from "../../api/types";
import type { Language } from "../../i18n/language";
import { TestProviders } from "../../test/providers";
import { EditFromSources, type ProcessingOfApi } from "./EditFromSources";

const ORIGINAL = "a2".repeat(16);
const VERSION = "ee".repeat(16);

function version(changes: Partial<ProductDetail> = {}): ProductDetail {
  return {
    id: VERSION,
    satellite: "goes-19",
    channel: null,
    region: "Full Disk",
    productType: "enhanced",
    format: "png",
    status: "complete",
    media: "image",
    time: "2026-11-14T12:00:00.000Z",
    timeFromReception: false,
    widthPx: 5424,
    heightPx: 5424,
    bitDepth: 8,
    reception: "goes19",
    sizeBytes: 9_400_000,
    indexedAt: "2026-11-14T12:30:00.000Z",
    checksum: "c".repeat(64),
    checksumAlgorithm: "sha256",
    plugin: "swr-image-proc",
    derivedFrom: ORIGINAL,
    ...changes,
  };
}

const RECORD: ProcessingEntry = {
  id: VERSION,
  kind: "chain",
  chain: [{ id: "invert", version: 1, parameters: {} }],
  createdAt: "2026-11-25T10:00:00Z",
  softwareVersion: "0.3.0",
  parents: [{ id: ORIGINAL, available: true }],
  reapplicable: true,
};

async function show(
  api: ProcessingOfApi,
  product = version(),
  language?: Language,
) {
  render(
    <TestProviders language={language}>
      <MemoryRouter>
        <EditFromSources
          product={product}
          getProcessingOf={api}
          context={new URLSearchParams("page=2")}
        />
      </MemoryRouter>
    </TestProviders>,
  );
  await act(async () => {
    for (let n = 0; n < 8; n += 1) await Promise.resolve();
  });
}

describe("the Edit action of a derived product in the viewer (task 273)", () => {
  it("opens the enhancement screen on the original with the version to prefill from, keeping the gallery parameters", async () => {
    const api = vi.fn<ProcessingOfApi>(() => Promise.resolve(RECORD));
    await show(api);
    expect(api).toHaveBeenCalledWith(ORIGINAL, VERSION, expect.anything());
    const link = screen.getByRole("link", { name: "Edit" });
    expect(link).toHaveAttribute(
      "href",
      `/image-enhancement?page=2&product=${ORIGINAL}&edit=${VERSION}`,
    );
  });

  it("is disabled with the reason when the product has no recorded recipe", async () => {
    const api: ProcessingOfApi = () =>
      Promise.reject(
        new ApiClientError({
          kind: "api",
          code: "image.version_not_found",
          message: "m",
          status: 404,
          errorClass: "not_found",
        }),
      );
    await show(api);
    const button = screen.getByRole("button", { name: "Edit" });
    expect(button).toBeDisabled();
    expect(button).toHaveAccessibleDescription(
      /made before recipes were recorded/,
    );
    expect(screen.queryByRole("link", { name: "Edit" })).toBeNull();
  });

  it("is disabled while the record is read and when it cannot be read as a recipe", async () => {
    await show(() => new Promise(() => undefined));
    expect(screen.getByRole("button", { name: "Edit" })).toBeDisabled();
    expect(
      screen.getByText("Looking for the recipe of this product…"),
    ).toBeInTheDocument();
  });

  it("marks an animation Unsupported without asking the server", async () => {
    const api = vi.fn<ProcessingOfApi>(() => Promise.resolve(RECORD));
    await show(
      api,
      version({ productType: "animation", media: "other", format: "gif" }),
    );
    expect(api).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "Edit" })).toBeDisabled();
    expect(screen.getByText("Unsupported")).toBeInTheDocument();
    expect(screen.getByText(/open one of its frames/)).toBeInTheDocument();
  });

  it("is in Brazilian Portuguese", async () => {
    await show(() => Promise.resolve(RECORD), version(), "pt-BR");
    expect(screen.getByRole("link", { name: "Editar" })).toBeInTheDocument();
  });
});
