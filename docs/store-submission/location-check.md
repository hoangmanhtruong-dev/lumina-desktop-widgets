# Installed MSIX · Weather location check

Use Lumina Desktop Widgets **0.1.7.0** from Windows Search. Close any workspace
build first so the running process belongs to the WindowsApps package. Use
**Widget Manager → Weather → Settings**.

| Case | Action on the test account | Expected result | Evidence to record |
|---|---|---|---|
| Manual city | Select Hanoi, then London. | Each city shows its forecast independent of the Windows location choice. | City name and displayed forecast |
| Allow location | In Windows Location settings, enable the applicable location control. Return to Weather and select Use my location. If Windows prompts, choose Allow. | The status changes from checking to loading or ready in a supported region. Outside Vietnam and the UK, Weather shows the unsupported-area message. | Status text, country-level result and app version |
| Deny location | On an isolated test account or VM, deny the prompt, or turn off the applicable location control in Windows Settings. Return to Weather and select Use my location. | Weather shows that Windows did not grant location access, or that Windows could not determine the location when the service is unavailable. Manual city selection still works. | Status text and confirmation that a city forecast works afterwards |
| Restore | Return the test account's location controls to their starting state. | The user's original privacy preference is restored. | Whether the setting was restored |

Prompt behavior varies with the user's earlier choice and with Windows
configuration. Record only the result shown by the app. Avoid including
coordinates, personal notes or account details in evidence.

## Observed on 2026-11-17

- **Allow — passed.** The tester's screenshot shows “My location · Partly
  cloudy,” 29°C, and three days of MET Norway forecasts on the installed
  0.1.7.0 test build.
- **Manual city fallback — passed.** The tester's screenshot shows
  “Hanoi · Rain,” 28°C, and three days of MET Norway forecasts.
- **Deny — status awaiting confirmation.** The tester reported exercising
  this branch. The screenshot confirms the manual fallback, but does not
  show the status under Use my location immediately after denial.
