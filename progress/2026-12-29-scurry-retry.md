Scurry beta 12 keeps the reviewed commit pin for all consumers. A failed result, producer or Preflight upload gets one more attempt with the same immutable name. Failure still stops the job. No test retry or permission change.

Verify with `git grep orimovo/scurry -- .github` and check the checkout ref in compatibility.yml. Hosted Scurry run 52494894046 passed, including the Windows Preflight receipt. A live upload timeout has not been induced.
