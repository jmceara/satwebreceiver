// SPDX-License-Identifier: GPL-3.0-or-later

import { Radio } from "lucide-react";
import { Link } from "react-router";

import { useCan } from "../../../app/permissions";
import { EmptyState } from "../../../components/EmptyState";
import { ErrorBlock } from "../../../components/ErrorBlock";
import { LoadingIndicator } from "../../../components/LoadingIndicator";
import { MeasurementValue } from "../../../components/MeasurementValue";
import { useUntitledName } from "../../../components/productType";
import { ThumbnailImage } from "../../../components/ThumbnailCard";
import { Value } from "../../../components/Value";
import { useI18n } from "../../../i18n/useI18n";
import type { ProductItem } from "../../../api/types";
import { PipelineStateBadge } from "../../pipeline-manager/PipelineState";
import { usePipelines } from "../../pipeline-manager/usePipelines";
import { usePageData } from "../data/PageData";
import { useSystemOverview } from "../useSystemOverview";
import { useNewestImages } from "./newestImages";
import { useWidgetServices } from "./services";

const SECONDS_PER_DAY = 86_400;
/** The instances the story lists; the rest are counted. */
export const STORY_INSTANCES = 3;

/** The name of an image as the strip names it: the satellite and the channel, else the product title. */
export function useImageName(): (product: ProductItem) => string {
  const { t } = useI18n();
  const untitled = useUntitledName();
  return (product) =>
    product.channel === null
      ? untitled(product)
      : `${product.satellite ?? ""} ${t("gallery.channel", { channel: product.channel })}`.trim();
}

/** The time the station has been up, as the General block writes it. */
export function useUptimeText(): (seconds: number) => string {
  const { t } = useI18n();
  return (seconds) => {
    const days = Math.floor(seconds / SECONDS_PER_DAY);
    const rest = seconds % SECONDS_PER_DAY;
    const clock = [
      Math.floor(rest / 3600),
      Math.floor((rest % 3600) / 60),
      rest % 60,
    ]
      .map((part) => String(part).padStart(2, "0"))
      .join(":");
    return days > 0
      ? t("dashboard.uptimeWithDays", { days, time: clock })
      : clock;
  };
}

function LatestImage() {
  const { t, formatDateTime } = useI18n();
  const nameOf = useImageName();
  const newest = useNewestImages(1);
  if (newest.status === "loading") return <LoadingIndicator />;
  if (newest.status === "error")
    return <ErrorBlock error={newest.error} onRetry={newest.reload} />;
  const product = newest.items[0];
  if (product === undefined) {
    return (
      <EmptyState icon={Radio} title={t("stationStory.noImageTitle")}>
        {t("stationStory.noImageText")}
      </EmptyState>
    );
  }
  return (
    <figure className="story-image">
      <Link
        className="story-image-link"
        to={{
          pathname: "/image-viewer",
          search: `?product=${encodeURIComponent(product.id)}`,
        }}
        aria-label={t("stationStory.openImage", { name: nameOf(product) })}
      >
        <ThumbnailImage product={product} />
      </Link>
      <figcaption>
        <span className="story-image-name">{nameOf(product)}</span>
        <time className="story-image-time" dateTime={product.time}>
          {t("stationStory.latestImage", {
            time: formatDateTime(new Date(product.time), "utc"),
          })}
        </time>
      </figcaption>
    </figure>
  );
}

/**
 * The story of the station (task 410): the newest image, the state of each receiving pipeline with its satellite, how long the
 * station has been up, and the images and the MER the pipelines report. Every figure is read from the station; a figure
 * without a source is a dash. The image is shown only to a person who may see images.
 */
export default function StationStoryWidget() {
  const { t } = useI18n();
  const { processing, overview } = useWidgetServices();
  const canImages = useCan("images.view");
  const pipelines = usePipelines(processing.pipelines);
  const system = useSystemOverview(overview);
  const { monitor } = usePageData();
  const uptimeText = useUptimeText();

  if (pipelines.status === "loading") return <LoadingIndicator />;
  if (pipelines.status === "error")
    return <ErrorBlock error={pipelines.error} onRetry={pipelines.reload} />;
  const { instances } = pipelines.list;
  const stale = monitor.status === "ready" ? monitor.stale : false;
  const images =
    monitor.status === "ready"
      ? monitor.measurement("pipeline.images_received")
      : undefined;
  const mer =
    monitor.status === "ready"
      ? monitor.measurement("pipeline.mer_db")
      : undefined;

  return (
    <div className="story-box">
      <div className="story" data-with-image={canImages}>
        {canImages && <LatestImage />}
        <div className="story-facts">
          {instances.length === 0 ? (
            <p className="story-none">{t("stationStory.noPipeline")}</p>
          ) : (
            <ul
              className="story-pipelines"
              aria-label={t("stationStory.pipelines")}
            >
              {instances.slice(0, STORY_INSTANCES).map((instance) => (
                <li key={instance.name}>
                  <span className="story-satellite">
                    {instance.satellite ?? instance.name}
                  </span>
                  <PipelineStateBadge state={instance.state} />
                </li>
              ))}
              {instances.length > STORY_INSTANCES && (
                <li className="story-more">
                  {t("stationStory.more", {
                    count: instances.length - STORY_INSTANCES,
                  })}
                </li>
              )}
            </ul>
          )}
          <dl className="story-numbers">
            <div>
              <dt>{t("stationStory.up")}</dt>
              <dd>
                <Value
                  value={
                    system.status === "ready"
                      ? uptimeText(system.uptimeSeconds)
                      : null
                  }
                  stale={system.status === "ready" ? system.stale : false}
                />
              </dd>
            </div>
            <div>
              <dt>{t("dashboard.imagesReceived")}</dt>
              <dd>
                {images === undefined ? (
                  <Value value={null} />
                ) : (
                  <MeasurementValue measurement={images} stale={stale} />
                )}
              </dd>
            </div>
            <div>
              <dt>{t("stationStory.mer")}</dt>
              <dd>
                {mer === undefined ? (
                  <Value value={null} />
                ) : (
                  <MeasurementValue measurement={mer} stale={stale} />
                )}
              </dd>
            </div>
          </dl>
        </div>
      </div>
    </div>
  );
}
