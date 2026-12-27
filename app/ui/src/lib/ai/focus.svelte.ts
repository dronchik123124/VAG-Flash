/** The step or guide on screen, so "this step" in a question means something. */
export const focus = $state<{
  stepKey: string | null;
  guideId: string | null;
  /** Set before going to the Guides page to land on one guide. */
  wantedGuide: string | null;
}>({
  stepKey: null,
  guideId: null,
  wantedGuide: null
});
