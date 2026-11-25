// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createMemoryRouter, RouterProvider } from "react-router";
import { describe, expect, it, vi } from "vitest";

import type { CompositionServices, Recipe } from "../../api/composition";
import type { OperationInfo, OperationList } from "../../api/enhancement";
import { ApiClientError } from "../../api/errors";
import type { ProcessingEntry } from "../../api/processing";
import type { ProductDetail } from "../../api/types";
import {
  ANCHOR,
  SOURCE_IDS,
  catalog,
  resolution,
  savedComposition,
  siblings,
} from "../../test/compositionFixtures";
import { TestProviders } from "../../test/providers";
import {
  ImageEnhancementPage,
  type EnhancementServices,
} from "./ImageEnhancementPage";

const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 1, 2, 3]);
const RED = SOURCE_IDS["2"];
const VERSION = "ee".repeat(16);

const OVERLAY: OperationInfo = {
  id: "overlay",
  version: 1,
  bitDepth: "preserved",
  channels: "any",
  parameters: [
    { name: "borders", type: "boolean", default: true, unit: "" },
    { name: "states", type: "boolean", default: false, unit: "" },
    { name: "grid", type: "boolean", default: false, unit: "" },
    {
      name: "gridStep",
      type: "integer",
      min: 1,
      max: 30,
      default: 10,
      scale: 1,
      unit: "°",
    },
  ],
};
const OPERATIONS: OperationList = {
  operations: [
    {
      id: "invert",
      version: 1,
      bitDepth: "preserved",
      channels: "gray",
      parameters: [],
    },
    {
      id: "gamma",
      version: 1,
      bitDepth: "preserved",
      channels: "gray",
      parameters: [
        {
          name: "gamma",
          type: "integer",
          min: 10,
          max: 1000,
          default: 100,
          scale: 100,
          unit: "",
        },
      ],
    },
    OVERLAY,
    {
      id: "annotate",
      version: 1,
      bitDepth: "preserved",
      channels: "any",
      parameters: [
        { name: "legend", type: "boolean", default: true, unit: "" },
      ],
    },
  ],
  maxSteps: 16,
  minPreviewSide: 64,
  maxPreviewSide: 2048,
};

/** The false colour of task 105 as the processing history records it: every member written out. */
const FALSE_COLOUR: Recipe = {
  schema: 1,
  name: "False colour (FC)",
  roles: {
    red: { channel: "2" },
    green: { channel: "13" },
    blue: { channel: "13" },
  },
  merge: { kind: "lookup2d", table: "wxstar", curve: "wxstar" },
};
const BORDERS = {
  id: "overlay",
  version: 1,
  parameters: { borders: true, states: false, grid: false, gridStep: 10 },
};

function product(changes: Partial<ProductDetail> = {}): ProductDetail {
  return {
    id: RED,
    satellite: "goes-19",
    channel: "2",
    region: "Full Disk",
    productType: "image-abi",
    format: "png",
    status: "complete",
    media: "image",
    time: "2026-11-14T12:00:00.000Z",
    timeFromReception: false,
    widthPx: 5424,
    heightPx: 5424,
    bitDepth: 10,
    reception: "goes19",
    sizeBytes: 29_400_000,
    indexedAt: "2026-11-14T12:30:00.000Z",
    checksum: "c".repeat(64),
    checksumAlgorithm: "sha256",
    plugin: "goes-hrit",
    ...changes,
  };
}

function record(changes: Partial<ProcessingEntry> = {}): ProcessingEntry {
  return {
    id: VERSION,
    kind: "composition",
    chain: [],
    recipe: { ...FALSE_COLOUR, post: [BORDERS] },
    createdAt: "2026-11-25T10:00:00Z",
    softwareVersion: "0.3.0",
    parents: [
      { role: "red", id: RED, available: true },
      { role: "green", id: ANCHOR, available: true },
      { role: "blue", id: ANCHOR, available: true },
    ],
    reapplicable: false,
    ...changes,
  };
}

const urlOf = (input: RequestInfo | URL): string =>
  typeof input === "string"
    ? input
    : input instanceof URL
      ? input.href
      : input.url;
const bodyOf = (init: RequestInit | undefined): string =>
  typeof init?.body === "string" ? init.body : "";

function harness(found: () => Promise<ProcessingEntry>) {
  const composition: CompositionServices = {
    getCompositions: () => Promise.resolve(catalog()),
    getScanSiblings: () => Promise.resolve(siblings()),
    resolve: (subject) =>
      "recipe" in subject
        ? Promise.resolve(resolution(subject.recipe))
        : Promise.reject(new Error("not used")),
    saveComposition: vi.fn<CompositionServices["saveComposition"]>(() =>
      Promise.resolve(savedComposition()),
    ),
    putRecipe: () => Promise.reject(new Error("not used")),
    deleteRecipe: () => Promise.reject(new Error("not used")),
  };
  const getProcessingOf = vi.fn<
    NonNullable<EnhancementServices["api"]["getProcessingOf"]>
  >(() => found());
  const fetcher = vi.fn<typeof fetch>((input) => {
    const variant = urlOf(input).endsWith("/compositions/preview")
      ? "composition-preview"
      : "display-rendition";
    return Promise.resolve(
      new Response(PNG, {
        headers: {
          "Content-Type": "image/png",
          "X-Image-Variant": variant,
          "X-Image-Channels": "3",
          "X-Image-Width": "1024",
          "X-Image-Height": "1024",
        },
      }),
    );
  });
  const services: EnhancementServices = {
    api: {
      getProduct: () => Promise.resolve(product()),
      getImageOperations: () => Promise.resolve(OPERATIONS),
      getEnhancements: () => Promise.resolve({ items: [], maxVersions: 100 }),
      saveEnhancement: () => Promise.reject(new Error("not used")),
      getImageTables: () =>
        Promise.resolve({
          builtin: [],
          imported: [],
          limits: {
            maxBytes: 65_536,
            maxStrip: 4096,
            maxImported: 32,
            maxTextBytes: 8192,
            maxName: 64,
          },
        }),
      importImageTable: () => Promise.reject(new Error("not used")),
      deleteImageTable: () => Promise.reject(new Error("not used")),
      getProcessingOf,
    },
    composition,
    fetcher,
    debounceMs: 5,
    busyDelayMs: 5,
    retryDelayMs: 0,
  };
  const previews = () =>
    fetcher.mock.calls
      .filter(([input]) => urlOf(input).endsWith("/compositions/preview"))
      .map(
        ([, init]) =>
          JSON.parse(bodyOf(init)) as {
            sources: Record<string, string>;
            post?: unknown[];
          },
      );
  return { services, composition, getProcessingOf, previews };
}

const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 20));
  });

async function open(h: ReturnType<typeof harness>) {
  const router = createMemoryRouter(
    [
      {
        path: "/image-enhancement",
        element: <ImageEnhancementPage services={h.services} />,
      },
    ],
    {
      initialEntries: [`/image-enhancement?product=${RED}&edit=${VERSION}`],
    },
  );
  render(
    <TestProviders>
      <RouterProvider router={router} />
    </TestProviders>,
  );
  for (let n = 0; n < 4; n += 1) await settle();
  return userEvent.setup();
}

describe("editing a derived product from its sources (task 273)", () => {
  it("opens a false colour prefilled with its recipe, sources and borders; the operator enables the grid and saves a new product", async () => {
    const h = harness(() => Promise.resolve(record()));
    const user = await open(h);
    expect(h.getProcessingOf).toHaveBeenCalledWith(
      RED,
      VERSION,
      expect.anything(),
    );
    expect(screen.getByText("Editing a stored product")).toBeInTheDocument();
    expect(
      screen.getByRole("tab", { name: "RGB composition" }),
    ).toHaveAttribute("aria-selected", "true");
    expect(
      screen.getByText(
        /The sources are the files the edited product was made from/,
      ),
    ).toBeInTheDocument();
    // The map and legend steps are those of the product: the borders, without the grid.
    const post = document.querySelector<HTMLElement>('[data-stage="post"]');
    if (post === null) throw new Error("no map and legend stage");
    expect(within(post).getAllByRole("listitem")).toHaveLength(1);
    expect(
      within(within(post).getByRole("listitem")).getByText("Map overlay"),
    ).toBeInTheDocument();
    const grid = within(post).getByRole("switch", { name: /^Graticule$/ });
    expect(grid).not.toBeChecked();
    expect(
      within(post).getByRole("switch", { name: /^Borders and coastlines/ }),
    ).toBeChecked();
    // The preview is asked for the files the product was made from, with its borders.
    const first = h.previews().at(-1);
    expect(first?.sources).toEqual({ red: RED, green: ANCHOR, blue: ANCHOR });
    expect(first?.post).toEqual([
      {
        id: "overlay",
        version: 1,
        parameters: { borders: true, states: false, grid: false, gridStep: 10 },
      },
    ]);

    await user.click(grid);
    await settle();
    await settle();
    expect(h.previews().at(-1)?.post).toEqual([
      {
        id: "overlay",
        version: 1,
        parameters: { borders: true, states: false, grid: true, gridStep: 10 },
      },
    ]);
    await user.click(screen.getByRole("button", { name: "Save composition" }));
    await settle();
    expect(h.composition.saveComposition).toHaveBeenCalledTimes(1);
    const [saved, sources, steps] =
      vi.mocked(h.composition.saveComposition).mock.calls[0] ?? [];
    expect(saved).toMatchObject({
      name: "False colour (FC)",
      merge: FALSE_COLOUR.merge,
      roles: { red: { channel: "2" }, green: { channel: "13" } },
    });
    expect(saved).not.toHaveProperty("post");
    expect(sources).toEqual({ red: RED, green: ANCHOR, blue: ANCHOR });
    expect(steps).toEqual([
      {
        id: "overlay",
        version: 1,
        parameters: { borders: true, states: false, grid: true, gridStep: 10 },
      },
    ]);
    expect(screen.getByText("Composition stored")).toBeInTheDocument();
  });

  it("prefills the chain of a version made by a chain", async () => {
    const chain = [
      { id: "invert", version: 1, parameters: {} },
      { id: "gamma", version: 1, parameters: { gamma: 150 } },
    ];
    const h = harness(() =>
      Promise.resolve(
        record({
          kind: "chain",
          chain,
          recipe: undefined,
          parents: [{ id: RED, available: true }],
        }),
      ),
    );
    await open(h);
    expect(
      screen.getByRole("tab", { name: "Operation chain" }),
    ).toHaveAttribute("aria-selected", "true");
    // Both steps, the gamma with its recorded value.
    const gamma = screen.getByDisplayValue("1.50").closest("li");
    if (gamma === null) throw new Error("no gamma step");
    const list = gamma.parentElement;
    expect(list?.children).toHaveLength(2);
    expect(
      screen.getByText(/The chain is the one that made the product/),
    ).toBeInTheDocument();
  });

  it("says a product made before recipes were recorded cannot prefill the editor", async () => {
    const h = harness(() =>
      Promise.reject(
        new ApiClientError({
          kind: "api",
          code: "image.version_not_found",
          message: "m",
          status: 404,
          errorClass: "not_found",
        }),
      ),
    );
    await open(h);
    expect(
      screen.getByText("No recipe recorded for this product"),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("tab", { name: "Operation chain" }),
    ).toHaveAttribute("aria-selected", "true");
  });
});
