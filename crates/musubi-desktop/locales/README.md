# Musubi's languages

Each language is one folder named by its tag (`es`, `pt-BR`, `zh-Hans`) holding
`musubi.ftl`, a [Fluent](https://projectfluent.org) file. Musubi builds in every folder
here; adding a language needs no change to the code.

- `en-US/musubi.ftl` is the source: every message the code shows, by a stable id, with
  notes for translators in its `##` section headings. Change the English there; the id
  stays.
- Other languages translate any part of it. A message a language lacks falls back to its
  parent language (`es` for `es-MX`) and then to English, one message at a time.
- Every file starts with `language-name`, the language's name in itself, for Settings.
- Values arrive by name, as in `{ $percent }`, and may be placed anywhere the language
  needs. Plurals follow the language's own categories (`one`, `few`, `many`, `other`...):

  ```ftl
  fired-times = { $count ->
          [one] Fired once
         *[other] Fired { $count } times
      }
  ```

`cargo test -p musubi-desktop` checks that every file parses and names only messages
English has. Run Musubi with `MUSUBI_PSEUDO=1` to see every string accented and a third
longer, which shows text that does not fit and text that skips translation.
