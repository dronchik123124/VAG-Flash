# Desktop accessibility checks

Use a separate app profile with the catalog example below. Keep real drives and API credentials out of the test. Run the component tests for actions that would erase data, send a question or open a report on GitHub.

## Keyboard walkthrough

Use Tab and Shift+Tab to move, Space or Enter to activate a control, and Escape to cancel a dialog. Command+1 through Command+8 on macOS and Ctrl+1 through Ctrl+8 on Windows follow the sidebar order. With Start here skipped the digits end at 7. With a dialog open, these shortcuts must leave the dialog in place.

1. **Garage** - Press Tab and Enter on **Skip to content**. The next Tab should reach **Add car**. Name the example car, enter `MST2_EU_SK_ZR_P0478T` and MU `0478`. Expand train help. Open the photo dialog, move in both directions and press Escape. Focus should return to the photo button. Save, expand the version details and cancel an edit and a deletion.
2. **Prepare** - Select the example car and the firmware goal. Inspect compatibility, the recipe and warnings. Start the job, open the manual file picker and cancel. Save the job and return to Prepare to find it again.
3. **Library** - Reach the logo picker, expand the radio database builder and move from its format selector to the file button. Use test files for any imports.
4. **Drives** - Check the tab order through available actions. Run the format dialog tests with a simulated drive to check the deliberate confirmation and Escape paths.
5. **Guides** - Tab past the family and procedure selectors. Move between steps with the arrow keys, expand the phone guide and inspect the destination. Check that print and source controls have descriptive names.
6. **Assistant** - Tab to the local error lookup and enter `1555`. Check the result and source. Use a mocked chat to test sending, waiting and preserving the next draft.
7. **Settings** - Select a theme with the arrow keys. Switch between English and Ukrainian. Check the page title, document language and focus on the language selector. Restore the original preferences.

## VoiceOver on macOS

Note whether VoiceOver is already running. With VAG Flash in front, enable VoiceOver if needed. Confirm that it announces the Garage page, **Skip to content**, the main area, **Add car** and the name field on the new page. Check the control names and roles against what is displayed. Restore the original VoiceOver state after the test.

## Automated coverage

Run `pnpm -C app/ui test` for keyboard behavior, dialog focus, localized titles, text contrast and focus rings. The [Windows CI job](../../.github/workflows/ci.yml) builds a debug app on a disposable runner. Its [launcher](../../.github/accessibility.ps1) sets a local WebView2 debugging port for that build only. It matches EdgeDriver to the active WebView2 runtime and connects through tauri-driver.

The [desktop test](../../.github/accessibility.mjs) opens every sidebar destination and the new car form with Enter. It waits for the guide article and checks WCAG 2.0 and 2.1 A and AA rules with axe. A failed audit identifies the page, rule and affected nodes. Manual checks cover focus order and spoken feedback that an automated scan cannot establish.
