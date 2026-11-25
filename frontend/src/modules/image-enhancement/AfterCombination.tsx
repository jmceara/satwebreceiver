// SPDX-License-Identifier: GPL-3.0-or-later

import type { OperationList } from "../../api/enhancement";
import { isApiClientError } from "../../api/errors";
import { useI18n } from "../../i18n/useI18n";
import { NO_PROBLEMS, sortProblems, type EditorStep } from "./chain";
import { ChainEditor, type ChainLabels } from "./ChainEditor";
import { allowedOperations } from "./composition";
import { POST_OPERATIONS, postFields } from "./recipeEdit";
import type { TableCatalog } from "./TablePicker";
import type { Names } from "./useNames";

interface AfterCombinationProps {
  readonly operations: OperationList;
  readonly steps: readonly EditorStep[];
  readonly onChange: (steps: readonly EditorStep[]) => void;
  readonly nextKey: () => number;
  readonly names: Names;
  readonly catalog: TableCatalog;
  /** The last refusal of the preview or the save: the problems of these steps are shown on them. */
  readonly failure: unknown;
}

/**
 * The steps applied to the finished colour picture of a composition or a composite (task 273): the map overlay (borders,
 * states, the latitude and longitude grid) and the legend and caption band, the finish the automatic rules give their
 * products. The overlay needs the navigation of the sources; the server says so when they have none.
 */
export function AfterCombination({
  operations,
  steps,
  onChange,
  nextKey,
  names,
  catalog,
  failure,
}: AfterCombinationProps) {
  const { t } = useI18n();
  const labels: ChainLabels = {
    title: t("imageEnhancement.post.title"),
    subtitle: t("imageEnhancement.post.subtitle"),
    operation: t("imageEnhancement.composition.stage.operation", {
      stage: t("imageEnhancement.post.name"),
    }),
    add: t("imageEnhancement.composition.stage.add", {
      stage: t("imageEnhancement.post.name"),
    }),
    reset: t("imageEnhancement.composition.stage.reset"),
    emptyTitle: t("imageEnhancement.composition.stage.emptyTitle"),
    emptyText: t("imageEnhancement.post.emptyText"),
  };
  const problems =
    isApiClientError(failure) && failure.code === "image.invalid_chain"
      ? sortProblems(postFields(failure.fields))
      : NO_PROBLEMS;
  return (
    <div data-stage="post">
      <ChainEditor
        operations={allowedOperations(operations.operations, POST_OPERATIONS)}
        maxSteps={POST_OPERATIONS.length}
        steps={steps}
        onChange={onChange}
        nextKey={nextKey}
        serverProblems={problems}
        names={names}
        catalog={catalog}
        labels={labels}
      />
    </div>
  );
}
