const MODE_KEYS = ["jeopardy", "attackDefense", "koth"];

/** Validate the public combined-board normalization contract under k6 or Node. */
export function validCombinedBoard(model, minimumModes = 2) {
  if (
    !Array.isArray(model?.items) ||
    model.items.length < 2 ||
    typeof model?.fullySettled !== "boolean"
  )
    return false;
  const modes = MODE_KEYS.filter((key) => model?.modes?.[key]?.active === true);
  if (modes.length < minimumModes) return false;
  const custom = model.overallWeights;
  if (custom != null && (
    MODE_KEYS.some((key) => !Number.isSafeInteger(custom[key]) || custom[key] < 0) ||
    MODE_KEYS.reduce((sum, key) => sum + custom[key], 0) !== 100
  )) return false;
  const useCustom = custom != null && modes.some((key) => custom[key] > 0);
  const weights = [];
  let totalWeight = 0;
  for (const key of MODE_KEYS) {
    const mode = model?.modes?.[key];
    if (mode?.active === true) {
      if (!Number.isSafeInteger(mode.challengeCount) || mode.challengeCount <= 0)
        return false;
      const units = useCustom ? custom[key] : mode.challengeCount;
      weights.push(units);
      totalWeight += units;
    } else if (mode?.challengeCount !== 0 || mode?.weight !== 0) {
      return false;
    }
  }
  for (let index = 0; index < modes.length; index += 1) {
    if (
      !Number.isFinite(model.modes[modes[index]].weight) ||
      Math.abs(model.modes[modes[index]].weight - weights[index] / totalWeight) >= 1e-9
    )
      return false;
  }

  // This validator runs on every sampled board. Keep it allocation-free per
  // team so strict semantic checking cannot become the load generator's
  // bottleneck when a fixture contains thousands of participants.
  for (const item of model.items) {
    if (
      !Number.isFinite(item?.score) ||
      item.score < 0 ||
      item.score > 100 ||
      !Number.isFinite(item?.projectedScore) ||
      item.projectedScore < 0 ||
      item.projectedScore > 100
    )
      return false;
    let settledTotal = 0;
    let projectedTotal = 0;
    for (let index = 0; index < modes.length; index += 1) {
      const component = item?.components?.[modes[index]];
      const settled = component?.score;
      const projected = component?.projectedScore;
      if (
        !Number.isFinite(settled) ||
        settled < 0 ||
        settled > 100 ||
        !Number.isFinite(projected) ||
        projected < 0 ||
        projected > 100
      )
        return false;
      settledTotal += settled * weights[index];
      projectedTotal += projected * weights[index];
    }
    if (
      Math.abs(settledTotal / totalWeight - item.score) >= 0.0002 ||
      Math.abs(projectedTotal / totalWeight - item.projectedScore) >= 0.0002
    )
      return false;
  }
  return true;
}
