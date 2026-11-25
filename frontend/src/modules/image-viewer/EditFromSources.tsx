// SPDX-License-Identifier: GPL-3.0-or-later

import { PencilLine } from "lucide-react";
import { useCallback, useId } from "react";
import { Link } from "react-router";

import { isApiClientError } from "../../api/errors";
import type { ProcessingEntry } from "../../api/processing";
import type { ProductDetail } from "../../api/types";
import { useRequest } from "../../api/useRequest";
import { useCan } from "../../app/permissions";
import { Button } from "../../components/Button";
import { Icon } from "../../components/Icon";
import { StateBadge } from "../../components/StateBadge";
import { useI18n } from "../../i18n/useI18n";
import { editLink } from "../image-enhancement/address";
import { editPlanOf } from "../image-enhancement/recipeEdit";

/** What the action needs from the API: the record of one version made from an original (task 106). */
export type ProcessingOfApi = (
  id: string,
  version: string,
  options?: { readonly signal?: AbortSignal },
) => Promise<ProcessingEntry>;

/** The product type of an exported animation (task 222): it has no recipe of its own, only the frames it shows. */
const ANIMATION_TYPE = "animation";

interface EditFromSourcesProps {
  readonly product: ProductDetail;
  readonly getProcessingOf: ProcessingOfApi;
  readonly context: URLSearchParams;
}

type Reason = "loading" | "noRecord" | "unreadable" | "failed";

/**
 * The "Edit" action of a derived product (task 273): opens the Image Enhancement screen prefilled with the process, the
 * parameters and the source images that made it, so the operator adds a grid, borders or a legend and stores a new product.
 * A version with no recorded recipe (made before the records existed) shows the action disabled with the reason; an
 * animation has no recipe of its own and is `Unsupported`. Shown only to who may process images.
 */
export function EditFromSources({
  product,
  getProcessingOf,
  context,
}: EditFromSourcesProps) {
  const { t } = useI18n();
  const canProcess = useCan("images.process");
  const reasonId = useId();
  const original = product.derivedFrom;
  const animation =
    product.productType === ANIMATION_TYPE || product.media !== "image";
  const wanted = canProcess && original !== undefined && !animation;
  const load = useCallback(
    (signal: AbortSignal) =>
      wanted
        ? getProcessingOf(original, product.id, { signal })
        : Promise.resolve(null),
    [wanted, getProcessingOf, original, product.id],
  );
  const request = useRequest(load);
  if (!canProcess || original === undefined) return null;
  if (animation) {
    return (
      <div className="viewer-edit">
        <Button
          variant="secondary"
          size="small"
          disabled
          aria-describedby={reasonId}
        >
          <Icon icon={PencilLine} />
          {t("viewer.edit.action")}
        </Button>
        <StateBadge state="Unsupported" />
        <p id={reasonId} className="enhance-note">
          {t("viewer.edit.animation")}
        </p>
      </div>
    );
  }
  let reason: Reason | null = null;
  if (request.status === "error" && request.data === null) {
    reason =
      isApiClientError(request.error) &&
      (request.error.status === 404 ||
        request.error.code === "image.version_not_found")
        ? "noRecord"
        : "failed";
  } else if (request.data === null || request.data.id !== product.id) {
    reason = "loading";
  } else if (editPlanOf(request.data) === null) {
    reason = "unreadable";
  }
  if (reason === null) {
    return (
      <div className="viewer-edit">
        <Link
          className="button button-secondary button-small"
          to={editLink(context, original, product.id)}
        >
          <Icon icon={PencilLine} />
          {t("viewer.edit.action")}
        </Link>
        <p className="enhance-note">{t("viewer.edit.help")}</p>
      </div>
    );
  }
  return (
    <div className="viewer-edit">
      <Button
        variant="secondary"
        size="small"
        disabled
        aria-describedby={reasonId}
      >
        <Icon icon={PencilLine} />
        {t("viewer.edit.action")}
      </Button>
      <p id={reasonId} className="enhance-note">
        {t(`viewer.edit.reason.${reason}`)}
      </p>
    </div>
  );
}
