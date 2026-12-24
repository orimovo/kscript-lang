# A rerun reads the translation batch it already paid for

- The v0.16.0 `translate` job hit its 350-minute limit while the retry batch was still running.
- A rerun would not have read it: only the first batch was matched, and retried pieces had no attempts left.
- `tools/docs_translate.py` now reads every unread batch first and marks each one as read.
- Check: `python3 -B tools/test_docs_translate.py`. The real API was not called.
