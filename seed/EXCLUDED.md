# What the seed list leaves out

The rules are Decision 1 in `README.md`. The first table is the curator's, made by reading the
shortlist, and `scripts/seed-candidates.py --build` reads it back (the package and registry columns).
The second is written by that command. A package in neither was ranked below the last one the list took.

## Well-known libraries that are not in the list

- **Licence.** GitHub reports no licence context9 indexes, so `library:seed` would refuse them:
  lodash, date-fns, ai (vercel/ai) (npm); numpy, matplotlib, torch, pillow, sympy, networkx, mypy, sphinx (PyPI); chrono,
  uuid, rocket, rustls (crates.io); JUnit (EPL), Lombok, Logback (Maven); sidekiq (RubyGems). Several of
  these have a permissive licence that GitHub does not recognise.
- **Fewer than 10 doc files and no docs site.** ws, uuid (npm); serde_json, anyhow, thiserror
  (crates.io); jackson-databind (Maven); logrus, zerolog, pkg/errors, google/uuid (Go); devise
  (RubyGems); ollama-python (PyPI). Also dotenv (its homepage is a product site), prost, gson,
  Caffeine, Hibernate ORM, utoipa, embedded-hal, redis-rb, stripe-ruby, PHP_CodeSniffer and
  anthropic-sdk-typescript.
- **Docs that cannot be indexed.** symfony/symfony (see the table below).
- **Below the quota's cut in the registry's ranking.** celery, scrapy (PyPI).
- **In neither npm ranking's top 1,000.** prisma, drizzle-orm, nuxt, astro, tRPC, next-auth, swr,
  preact, solid-js, sequelize, typeorm, chart.js (npm).

## Removed by reading

| Package | Registry | Reason |
| --- | --- | --- |
| `commander` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `mocha` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `undici-types` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `ajv` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `eslint-plugin-import` | npm | a shareable lint or commit config or a minor lint plugin, not a library asked about |
| `eslint-visitor-keys` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `ts-node` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `ts-jest` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `tsup` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `husky` | npm | a command-line tool (runner, package manager or release bot), not a library |
| `iconv-lite` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `webpack-cli` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `eslint-plugin-react` | npm | a shareable lint or commit config or a minor lint plugin, not a library asked about |
| `inquirer` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `nanoid` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `fs-extra` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `js-yaml` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `@rollup/plugin-node-resolve` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `tsx` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `yargs` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `gulp` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `@testing-library/jest-dom` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `pnpm` | npm | a command-line tool (runner, package manager or release bot), not a library |
| `core-js` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `eslint-plugin-promise` | npm | a shareable lint or commit config or a minor lint plugin, not a library asked about |
| `yaml` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `eslint-plugin-jsx-a11y` | npm | a shareable lint or commit config or a minor lint plugin, not a library asked about |
| `nyc` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `ts-loader` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `eslint-plugin-vue` | npm | a shareable lint or commit config or a minor lint plugin, not a library asked about |
| `@commitlint/config-conventional` | npm | a shareable lint or commit config or a minor lint plugin, not a library asked about |
| `@vitejs/plugin-react` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `@testing-library/user-event` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `nodemon` | npm | a command-line tool (runner, package manager or release bot), not a library |
| `fdir` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `eslint-config-standard` | npm | a shareable lint or commit config or a minor lint plugin, not a library asked about |
| `react-scripts` | npm | deprecated, discontinued or superseded |
| `typedoc` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `chokidar` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `karma` | npm | deprecated, discontinued or superseded |
| `@oxc-project/types` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `semantic-release` | npm | a command-line tool (runner, package manager or release bot), not a library |
| `eslint-config-airbnb` | npm | a shareable lint or commit config or a minor lint plugin, not a library asked about |
| `browserslist` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `@vue/cli-service` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `less` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `eslint-plugin-jest` | npm | a shareable lint or commit config or a minor lint plugin, not a library asked about |
| `lightningcss` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `parse5` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `tsdown` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `jose` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `execa` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `grunt` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `concurrently` | npm | a command-line tool (runner, package manager or release bot), not a library |
| `ava` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `async` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `flat-cache` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `release-it` | npm | a command-line tool (runner, package manager or release bot), not a library |
| `standard` | npm | a shareable lint or commit config or a minor lint plugin, not a library asked about |
| `fast-glob` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `tough-cookie` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `vue-tsc` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `@standard-schema/spec` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `pako` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `browserify` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `bluebird` | npm | deprecated, discontinued or superseded |
| `enzyme` | npm | deprecated, discontinued or superseded |
| `stylelint` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `jasmine-core` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `web-vitals` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `css-tree` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `underscore` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `tailwind-merge` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `tinybench` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `father` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `gaxios` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `commitizen` | npm | a command-line tool (runner, package manager or release bot), not a library |
| `rolldown` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `@changesets/cli` | npm | a command-line tool (runner, package manager or release bot), not a library |
| `fflate` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `@vue/test-utils` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `tsdx` | npm | deprecated, discontinued or superseded |
| `handlebars` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `@ant-design/web3-common` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `vuex` | npm | deprecated, discontinued or superseded |
| `jshint` | npm | deprecated, discontinued or superseded |
| `esprima` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `@testing-library/dom` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `eslint-plugin-unicorn` | npm | a shareable lint or commit config or a minor lint plugin, not a library asked about |
| `class-variance-authority` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `@floating-ui/dom` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `size-limit` | npm | a command-line tool (runner, package manager or release bot), not a library |
| `happy-dom` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `decimal.js` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `publint` | npm | a command-line tool (runner, package manager or release bot), not a library |
| `@angular/cli` | npm | a command-line tool (runner, package manager or release bot), not a library |
| `gulp-babel` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `jsdoc` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `cssnano` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `highlight.js` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `htmlparser2` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `nock` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `element-ui` | npm | deprecated, discontinued or superseded |
| `grunt-contrib-watch` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `coffee-script` | npm | deprecated, discontinued or superseded |
| `node-addon-api` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `d3-shape` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `flow-bin` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `codelyzer` | npm | deprecated, discontinued or superseded |
| `markdown-it` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `ng-packagr` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `grunt-contrib-uglify` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `yeoman-generator` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `ramda` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `lit` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `express-validator` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `axe-core` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `micromark-util-symbol` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `got` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `@deepseek-ai/cordis` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `prismjs` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `lz-string` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `conventional-changelog-cli` | npm | a command-line tool (runner, package manager or release bot), not a library |
| `superagent` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `@grpc/proto-loader` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `hermes-estree` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `svelte-check` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `@alifd/next` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `simple-git` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `bignumber.js` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `ioredis` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `browser-sync` | npm | a command-line tool (runner, package manager or release bot), not a library |
| `mysql2` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `http-proxy-middleware` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `react-hot-loader` | npm | deprecated, discontinued or superseded |
| `immutable` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `@testing-library/react-hooks` | npm | deprecated, discontinued or superseded |
| `@arethetypeswrong/cli` | npm | a command-line tool (runner, package manager or release bot), not a library |
| `dompurify` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `lerna` | npm | a command-line tool (runner, package manager or release bot), not a library |
| `remark-gfm` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `d3-scale` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `react-syntax-highlighter` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `react-markdown` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `xlsx` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `stylus` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `archiver` | npm | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `express-rate-limit` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `nan` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `react-i18next` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `@sveltejs/vite-plugin-svelte` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `@svgr/webpack` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `moment-timezone` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `turbo` | npm | a command-line tool (runner, package manager or release bot), not a library |
| `promise` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `@ant-design/icons` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `unified` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `big.js` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `metro-react-native-babel-preset` | npm | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `@antfu/eslint-config` | npm | a shareable lint or commit config or a minor lint plugin, not a library asked about |
| `unplugin` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `@earendil-works/pi-coding-agent` | npm | a command-line tool (runner, package manager or release bot), not a library |
| `remark-parse` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `@stylistic/eslint-plugin` | npm | a shareable lint or commit config or a minor lint plugin, not a library asked about |
| `@napi-rs/wasm-runtime` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `tinycolor2` | npm | plumbing mostly installed as another package's dependency; few coding questions about it |
| `urllib3` | pypi | plumbing mostly installed as another package's dependency; few coding questions about it |
| `pytest-cov` | pypi | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `pyyaml` | pypi | plumbing mostly installed as another package's dependency; few coding questions about it |
| `pluggy` | pypi | plumbing mostly installed as another package's dependency; few coding questions about it |
| `pygments` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `pytest-asyncio` | pypi | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `python-dotenv` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `setuptools` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `anyio` | pypi | plumbing mostly installed as another package's dependency; few coding questions about it |
| `twine` | pypi | a command-line tool (runner, package manager or release bot), not a library |
| `botocore` | pypi | plumbing mostly installed as another package's dependency; few coding questions about it |
| `six` | pypi | plumbing mostly installed as another package's dependency; few coding questions about it |
| `pre-commit` | pypi | a command-line tool (runner, package manager or release bot), not a library |
| `pyjwt` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `isort` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `psutil` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `platformdirs` | pypi | plumbing mostly installed as another package's dependency; few coding questions about it |
| `coverage` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `sphinx-rtd-theme` | pypi | a documentation theme or site plugin |
| `jmespath` | pypi | plumbing mostly installed as another package's dependency; few coding questions about it |
| `pydantic-settings` | pypi | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `markdown-it-py` | pypi | plumbing mostly installed as another package's dependency; few coding questions about it |
| `pip` | pypi | a command-line tool (runner, package manager or release bot), not a library |
| `lxml` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `fsspec` | pypi | plumbing mostly installed as another package's dependency; few coding questions about it |
| `pytest-mock` | pypi | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `aiobotocore` | pypi | plumbing mostly installed as another package's dependency; few coding questions about it |
| `yarl` | pypi | plumbing mostly installed as another package's dependency; few coding questions about it |
| `ipython` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `googleapis-common-protos` | pypi | interfaces, contracts or generated types only |
| `pytest-xdist` | pypi | a small helper, adapter or plugin of a listed tool; the slot goes to a library asked about more |
| `wrapt` | pypi | plumbing mostly installed as another package's dependency; few coding questions about it |
| `h5py` | pypi | plumbing mostly installed as another package's dependency; few coding questions about it |
| `pylint` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `tenacity` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `torchvision` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `hatchling` | pypi | plumbing mostly installed as another package's dependency; few coding questions about it |
| `joblib` | pypi | plumbing mostly installed as another package's dependency; few coding questions about it |
| `tox` | pypi | a command-line tool (runner, package manager or release bot), not a library |
| `pyparsing` | pypi | plumbing mostly installed as another package's dependency; few coding questions about it |
| `watchfiles` | pypi | plumbing mostly installed as another package's dependency; few coding questions about it |
| `grpcio-status` | pypi | interfaces, contracts or generated types only |
| `gitpython` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `shapely` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `prompt_toolkit` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `statsmodels` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `cachetools` | pypi | plumbing mostly installed as another package's dependency; few coding questions about it |
| `furo` | pypi | a documentation theme or site plugin |
| `fonttools` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `requests-oauthlib` | pypi | plumbing mostly installed as another package's dependency; few coding questions about it |
| `oauthlib` | pypi | plumbing mostly installed as another package's dependency; few coding questions about it |
| `aiosqlite` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `more-itertools` | pypi | plumbing mostly installed as another package's dependency; few coding questions about it |
| `ipywidgets` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `watchdog` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `werkzeug` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `markdown` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `xarray` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `virtualenv` | pypi | a command-line tool (runner, package manager or release bot), not a library |
| `google-genai` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `s3fs` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `python-docx` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `accelerate` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `nltk` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `validators` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `psycopg` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `tokenizers` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `pymupdf` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `geopandas` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `docker` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `itsdangerous` | pypi | plumbing mostly installed as another package's dependency; few coding questions about it |
| `prometheus-client` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `bandit` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `astropy` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `uv` | pypi | a command-line tool (runner, package manager or release bot), not a library |
| `pymysql` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `cython` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `h2` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `einops` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `jupyterlab` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `tree-sitter` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `xlsxwriter` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `azure-core` | pypi | interfaces, contracts or generated types only |
| `websocket-client` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `questionary` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `opentelemetry-instrumentation` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `blinker` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `google-api-python-client` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `safetensors` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `mpmath` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `paramiko` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `pynacl` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `narwhals` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `flatbuffers` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `pytest-benchmark` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `authlib` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `sentencepiece` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `asgiref` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `faiss-cpu` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `sentry-sdk` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `torchaudio` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `wandb` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `imageio` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `pyproj` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `graphviz` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `tensorboard` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `rapidfuzz` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `faker` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `python-pptx` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `notebook` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `sqlparse` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `future` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `librosa` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `nbconvert` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `babel` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `apscheduler` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `zarr` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `pyzmq` | pypi | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `ty` | pypi | a command-line tool (runner, package manager or release bot), not a library |
| `hashbrown` | crates | plumbing mostly installed as another package's dependency; few coding questions about it |
| `libc` | crates | plumbing mostly installed as another package's dependency; few coding questions about it |
| `tempfile` | crates | plumbing mostly installed as another package's dependency; few coding questions about it |
| `windows-sys` | crates | plumbing mostly installed as another package's dependency; few coding questions about it |
| `log` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `indexmap` | crates | plumbing mostly installed as another package's dependency; few coding questions about it |
| `itertools` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `toml` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `url` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `cc` | crates | plumbing mostly installed as another package's dependency; few coding questions about it |
| `smallvec` | crates | plumbing mostly installed as another package's dependency; few coding questions about it |
| `env_logger` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `flate2` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `time` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `zerocopy` | crates | plumbing mostly installed as another package's dependency; few coding questions about it |
| `bytemuck` | crates | plumbing mostly installed as another package's dependency; few coding questions about it |
| `crossbeam-utils` | crates | plumbing mostly installed as another package's dependency; few coding questions about it |
| `derive_more` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `rstest` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `rust_decimal` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `async-std` | crates | deprecated, discontinued or superseded |
| `pulldown-cmark` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `git2` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `libloading` | crates | plumbing mostly installed as another package's dependency; few coding questions about it |
| `postcard` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `winit` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `config` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `bumpalo` | crates | plumbing mostly installed as another package's dependency; few coding questions about it |
| `miette` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `scraper` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `similar` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `derive_builder` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `metrics` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `cortex-m` | crates | plumbing mostly installed as another package's dependency; few coding questions about it |
| `mimalloc` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `defmt` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `pest` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `gimli` | crates | plumbing mostly installed as another package's dependency; few coding questions about it |
| `hermit-abi` | crates | plumbing mostly installed as another package's dependency; few coding questions about it |
| `inquire` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `tokenizers` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `ron` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `syntect` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `snafu` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `ctor` | crates | plumbing mostly installed as another package's dependency; few coding questions about it |
| `home` | crates | plumbing mostly installed as another package's dependency; few coding questions about it |
| `bitvec` | crates | plumbing mostly installed as another package's dependency; few coding questions about it |
| `resvg` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `testcontainers` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `bon` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `minijinja` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `rkyv` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `smol_str` | crates | plumbing mostly installed as another package's dependency; few coding questions about it |
| `tabled` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `wit-bindgen` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `moka` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `ort` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `candle-core` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `combine` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `warp` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `cosmwasm-std` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `anchor-lang` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `polars` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `aws-sdk-s3` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `divan` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `wasmparser` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `redb` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `logos` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `clippy` | crates | a command-line tool (runner, package manager or release bot), not a library |
| `jni` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `plotters` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `alloy` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `safetensors` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `gix` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `lettre` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `symphonia` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `sqlparser` | crates | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `symfony/deprecation-contracts` | packagist | interfaces, contracts or generated types only |
| `symfony/polyfill-mbstring` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `psr/http-message` | packagist | interfaces, contracts or generated types only |
| `symfony/console` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/string` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/service-contracts` | packagist | interfaces, contracts or generated types only |
| `symfony/polyfill-intl-normalizer` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `psr/http-factory` | packagist | interfaces, contracts or generated types only |
| `symfony/finder` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/polyfill-intl-grapheme` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `illuminate/database` | packagist | a read-only split of laravel/framework with one doc file; the monorepo is listed |
| `symfony/polyfill-php80` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/process` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/yaml` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/framework-bundle` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/polyfill-ctype` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/event-dispatcher` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/event-dispatcher-contracts` | packagist | interfaces, contracts or generated types only |
| `symfony/dependency-injection` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/var-dumper` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/http-foundation` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `doctrine/lexer` | packagist | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `symfony/translation-contracts` | packagist | interfaces, contracts or generated types only |
| `symfony/http-kernel` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/mime` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/config` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/error-handler` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/routing` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/polyfill-intl-idn` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/translation` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `doctrine/inflector` | packagist | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `symfony/css-selector` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/mailer` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/phpunit-bridge` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/http-client` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `phar-io/version` | packagist | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `symfony/validator` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/filesystem` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `league/mime-type-detection` | packagist | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `symfony/browser-kit` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `league/uri` | packagist | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `symfony/form` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `composer/composer` | packagist | a command-line tool (runner, package manager or release bot), not a library |
| `symfony/cache` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/twig-bundle` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/serializer` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/dom-crawler` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/property-access` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `doctrine/annotations` | packagist | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `psy/psysh` | packagist | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `symfony/dotenv` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `doctrine/deprecations` | packagist | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `laravel/tinker` | packagist | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `symfony/security-bundle` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `slevomat/coding-standard` | packagist | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `symplify/easy-coding-standard` | packagist | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `symfony/options-resolver` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `symfony/monolog-bundle` | packagist | a read-only split of a Symfony component; its docs are not in it and symfony/symfony is listed |
| `php-http/discovery` | packagist | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.scala-lang:scala-library` | maven | an application, server or engine, not a library |
| `org.scala-lang:scala-reflect` | maven | plumbing mostly installed as another package's dependency; few coding questions about it |
| `org.testng:testng` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `joda-time:joda-time` | maven | deprecated, discontinued or superseded |
| `org.scalatest:scalatest_2.12` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.scala-js:scalajs-library_2.13` | maven | an application, server or engine, not a library |
| `org.hamcrest:hamcrest-all` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `com.alibaba:fastjson` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.jspecify:jspecify` | maven | interfaces, contracts or generated types only |
| `org.awaitility:awaitility` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `net.bytebuddy:byte-buddy` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.bouncycastle:bcprov-jdk15on` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.jetbrains.compose.runtime:runtime` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.codehaus.groovy:groovy-all` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `com.google.errorprone:error_prone_annotations` | maven | interfaces, contracts or generated types only |
| `com.github.spotbugs:spotbugs-annotations` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `io.dropwizard.metrics:metrics-core` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.jetbrains.kotlinx:kotlinx-datetime-jvm` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.scalacheck:scalacheck_2.12` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `com.google.auto.service:auto-service` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `io.swagger:swagger-annotations` | maven | interfaces, contracts or generated types only |
| `org.spockframework:spock-core` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.apache.avro:avro` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.openjdk.jmh:jmh-core` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.antlr:antlr4-runtime` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.quartz-scheduler:quartz` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.seleniumhq.selenium:selenium-java` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.skyscreamer:jsonassert` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `io.opentelemetry:opentelemetry-api` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `com.squareup.okio:okio` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `com.google.truth:truth` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `io.springfox:springfox-swagger2` | maven | deprecated, discontinued or superseded |
| `com.lmax:disruptor` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `com.google.api.grpc:proto-google-common-protos` | maven | interfaces, contracts or generated types only |
| `com.alibaba:druid` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.mongodb:mongo-java-driver` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.flywaydb:flyway-core` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.apache.thrift:libthrift` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `dev.zio:zio-test_3` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.typelevel:cats-effect_2.13` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `com.beust:jcommander` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `com.amazonaws:aws-java-sdk-s3` | maven | deprecated, discontinued or superseded |
| `org.immutables:value` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `io.prometheus:simpleclient` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `info.picocli:picocli` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.fusesource.jansi:jansi` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `com.baomidou:mybatis-plus-boot-starter` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `software.amazon.jsii:jsii-runtime` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.springframework.data:spring-data-redis` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.apache.tika:tika-core` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `com.microsoft.sqlserver:mssql-jdbc` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.mybatis.spring.boot:mybatis-spring-boot-starter` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `io.undertow:undertow-core` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `io.github.oshai:kotlin-logging-jvm` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `software.amazon.awscdk:aws-cdk-lib` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.webjars.bowergithub.polymer:polymer` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.scala-sbt:sbt` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.springdoc:springdoc-openapi-starter-webmvc-ui` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `org.springframework.data:spring-data-mongodb` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `com.google.api-client:google-api-client` | maven | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `go.uber.org/multierr` | go | plumbing mostly installed as another package's dependency; few coding questions about it |
| `go.uber.org/atomic` | go | plumbing mostly installed as another package's dependency; few coding questions about it |
| `github.com/fatih/color` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/spf13/afero` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/hashicorp/hcl` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/onsi/gomega` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/goccy/go-json` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `cloud.google.com/go` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/gabriel-vasile/mimetype` | go | plumbing mostly installed as another package's dependency; few coding questions about it |
| `github.com/hashicorp/go-version` | go | plumbing mostly installed as another package's dependency; few coding questions about it |
| `go.opentelemetry.io/contrib/instrumentation/net/http/otelhttp` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `google.golang.org/api` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/miekg/dns` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `go.etcd.io/bbolt` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/mattn/go-sqlite3` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/opencontainers/image-spec` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/asaskevich/govalidator` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/docker/docker` | go | an application, server or engine, not a library |
| `github.com/sourcegraph/conc` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/google/go-querystring` | go | plumbing mostly installed as another package's dependency; few coding questions about it |
| `github.com/go-kit/kit` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/gorilla/handlers` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/sergi/go-diff` | go | plumbing mostly installed as another package's dependency; few coding questions about it |
| `honnef.co/go/tools` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/docker/distribution` | go | an application, server or engine, not a library |
| `gonum.org/v1/gonum` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/nats-io/nats.go` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/Azure/azure-sdk-for-go` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/hashicorp/serf` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/envoyproxy/go-control-plane` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/quic-go/quic-go` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/coreos/etcd` | go | an application, server or engine, not a library |
| `github.com/Shopify/sarama` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `go.uber.org/mock` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/go-git/go-git/v5` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/yuin/goldmark` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/google/gnostic` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/nats-io/nats-server/v2` | go | an application, server or engine, not a library |
| `github.com/goccy/go-yaml` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/containerd/containerd` | go | an application, server or engine, not a library |
| `github.com/Masterminds/sprig/v3` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `cel.dev/expr` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/btcsuite/btcd` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `github.com/patrickmn/go-cache` | go | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `aws-sdk-core` | rubygems | plumbing mostly installed as another package's dependency; few coding questions about it |
| `yard` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `rest-client` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `octokit` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `mini_magick` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `net-ssh` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `selenium-webdriver` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `oj` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `google-apis-core` | rubygems | plumbing mostly installed as another package's dependency; few coding questions about it |
| `typhoeus` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `google-cloud-core` | rubygems | interfaces, contracts or generated types only |
| `prism` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `database_cleaner` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `fastlane` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `elasticsearch-api` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `grpc` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `git` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `lograge` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `haml` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `newrelic_rpm` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `sorbet-runtime` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `guard` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `debug` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `money` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `redis-store` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `dalli` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `cucumber` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `danger` | rubygems | a library, left out for a lower-ranked one that draws more coding questions (curator's choice) |
| `symfony/symfony` | packagist | its .md files are component notes, not docs, too many for a docs site to be crawled; symfony/symfony-docs has a licence GitHub does not recognise |
| `org.pegdown:pegdown` | maven | deprecated, discontinued or superseded |
| `com.datastax.cassandra:cassandra-driver-core` | maven | few docs, and its homepage is the database server's site, not the driver's |
| `cakephp/cakephp` | packagist | its docs are in cakephp/docs and its homepage is a landing page |
| `paragonie/random_compat` | packagist | deprecated, discontinued or superseded |
| `symfony/expression-language` | packagist | a read-only split of a Symfony component; its docs are not in it |
| `symfony/psr-http-message-bridge` | packagist | a read-only split of a Symfony component; its docs are not in it |
| `symfony/property-info` | packagist | a read-only split of a Symfony component; its docs are not in it |
| `symfony/var-exporter` | packagist | a read-only split of a Symfony component; its docs are not in it |
| `phpcompatibility/php-compatibility` | packagist | no docs in the repository, and its homepage is a blog |
| `laravel/sanctum` | packagist | its docs are in laravel/docs, which is listed |
| `react/promise` | packagist | no docs beyond the README |

## Removed by the filters

Written by `scripts/seed-candidates.py --build`, for candidates ranked above the last one kept.
Not listed one by one: 2818 packages with fewer than 1,000 stars; 211 packages with no GitHub repository in its metadata; 516 packages with repository not found.

| Package | Registry | Rank | Reason |
| --- | --- | --- | --- |
| `semver` | npm | 1 | 3 doc files and no docs site |
| `minimatch` | npm | 3 | licence BlueOak-1.0.0 is not one context9 indexes |
| `@types/node` | npm | 4 | licence NOASSERTION is not one context9 indexes |
| `debug` | npm | 5 | 0 doc files and no docs site |
| `lru-cache` | npm | 13 | licence BlueOak-1.0.0 is not one context9 indexes |
| `ms` | npm | 15 | 0 doc files and no docs site |
| `picomatch` | npm | 17 | 1 doc files and no docs site |
| `tslib` | npm | 26 | licence 0BSD is not one context9 indexes |
| `chalk` | npm | 30 | 2 doc files and no docs site |
| `emoji-regex` | npm | 32 | 0 doc files and no docs site |
| `rimraf` | npm | 33 | licence BlueOak-1.0.0 is not one context9 indexes |
| `eslint-config-prettier` | npm | 39 | 0 doc files and no docs site |
| `type-fest` | npm | 40 | licence CC0-1.0 is not one context9 indexes |
| `glob` | npm | 43 | licence NOASSERTION is not one context9 indexes |
| `eslint-visitor-keys` | npm | 45 | 5 doc files and no docs site |
| `readable-stream` | npm | 47 | licence NOASSERTION is not one context9 indexes |
| `lodash` | npm | 48 | licence NOASSERTION is not one context9 indexes |
| `rollup` | npm | 52 | licence NOASSERTION is not one context9 indexes |
| `source-map` | npm | 53 | licence NOASSERTION is not one context9 indexes |
| `babel-loader` | npm | 56 | 2 doc files and no docs site |
| `p-limit` | npm | 62 | 1 doc files and no docs site |
| `eslint-plugin-prettier` | npm | 68 | 1 doc files and no docs site |
| `ws` | npm | 73 | 2 doc files and no docs site |
| `babel-eslint` | npm | 74 | archived or private |
| `mime-db` | npm | 76 | 0 doc files and no docs site |
| `css-loader` | npm | 83 | archived or private |
| `dotenv` | npm | 85 | 2 doc files and no docs site |
| `cross-env` | npm | 87 | archived or private |
| `autoprefixer` | npm | 89 | 0 doc files and no docs site |
| `mime-types` | npm | 90 | 0 doc files and no docs site |
| `inquirer` | npm | 91 | 4 doc files and no docs site |
| `lint-staged` | npm | 93 | 3 doc files and no docs site |
| `agent-base` | npm | 98 | licence none is not one context9 indexes |
| `style-loader` | npm | 109 | archived or private |
| `@rollup/plugin-node-resolve` | npm | 111 | 0 doc files and no docs site |
| `magic-string` | npm | 116 | 0 doc files and no docs site |
| `webpack-dev-server` | npm | 117 | 6 doc files and no docs site |
| `@modelcontextprotocol/sdk` | npm | 129 | licence NOASSERTION is not one context9 indexes |
| `uuid` | npm | 132 | 1 doc files and no docs site |
| `cross-spawn` | npm | 134 | 1 doc files and no docs site |
| `jsdom` | npm | 135 | licence NOASSERTION is not one context9 indexes |
| `tslint` | npm | 137 | archived or private |
| `babel-preset-env` | npm | 139 | archived or private |
| `picocolors` | npm | 144 | 0 doc files and no docs site |
| `sass-loader` | npm | 147 | 0 doc files and no docs site |
| `sinon` | npm | 154 | licence NOASSERTION is not one context9 indexes |
| `acorn` | npm | 158 | licence none is not one context9 indexes |
| `cookie` | npm | 160 | 0 doc files and no docs site |
| `prop-types` | npm | 161 | archived or private |
| `node-sass` | npm | 165 | archived or private |
| `source-map-js` | npm | 172 | a fork |
| `path-to-regexp` | npm | 174 | 0 doc files and no docs site |
| `html-webpack-plugin` | npm | 175 | 2 doc files and no docs site |
| `json5` | npm | 180 | licence NOASSERTION is not one context9 indexes |
| `graceful-fs` | npm | 189 | licence BlueOak-1.0.0 is not one context9 indexes |
| `file-loader` | npm | 196 | archived or private |
| `es-module-lexer` | npm | 199 | 0 doc files and no docs site |
| `@vitejs/plugin-react` | npm | 206 | 8 doc files and no docs site |
| `npm-run-all` | npm | 210 | 4 doc files and no docs site |
| `fast-deep-equal` | npm | 211 | 1 doc files and no docs site |
| `vite-plugin-dts` | npm | 213 | licence none is not one context9 indexes |
| `node-fetch` | npm | 214 | 8 doc files and no docs site |
| `ora` | npm | 217 | 0 doc files and no docs site |
| `request` | npm | 220 | 1 doc files and no docs site |
| `punycode` | npm | 222 | 0 doc files and no docs site |
| `rollup-plugin-terser` | npm | 223 | archived or private |
| `coveralls` | npm | 243 | licence NOASSERTION is not one context9 indexes |
| `postcss-loader` | npm | 247 | 0 doc files and no docs site |
| `eslint-config-airbnb` | npm | 254 | 1 doc files and no docs site |
| `qs` | npm | 261 | 0 doc files and no docs site |
| `url-loader` | npm | 267 | archived or private |
| `classnames` | npm | 273 | 1 doc files and no docs site |
| `jiti` | npm | 280 | 2 doc files and no docs site |
| `rollup-plugin-node-resolve` | npm | 281 | archived or private |
| `rollup-plugin-babel` | npm | 285 | archived or private |
| `istanbul` | npm | 289 | archived or private |
| `csstype` | npm | 293 | 3 doc files and no docs site |
| `rollup-plugin-commonjs` | npm | 301 | archived or private |
| `body-parser` | npm | 309 | 0 doc files and no docs site |
| `buffer` | npm | 316 | licence NOASSERTION is not one context9 indexes |
| `form-data` | npm | 327 | 0 doc files and no docs site |
| `http-errors` | npm | 335 | 0 doc files and no docs site |
| `require-from-string` | npm | 357 | archived or private |
| `open` | npm | 363 | 0 doc files and no docs site |
| `keyv` | npm | 377 | licence NOASSERTION is not one context9 indexes |
| `mime` | npm | 390 | 1 doc files and no docs site |
| `tape` | npm | 391 | 0 doc files and no docs site |
| `shelljs` | npm | 395 | 2 doc files and no docs site |
| `vue-loader` | npm | 397 | 0 doc files and no docs site |
| `clsx` | npm | 400 | 0 doc files and no docs site |
| `cors` | npm | 402 | 0 doc files and no docs site |
| `mkdirp` | npm | 407 | a fork |
| `extract-text-webpack-plugin` | npm | 409 | archived or private |
| `webpack-merge` | npm | 416 | 4 doc files and no docs site |
| `serve-static` | npm | 431 | 0 doc files and no docs site |
| `mini-css-extract-plugin` | npm | 454 | archived or private |
| `jsonwebtoken` | npm | 456 | 0 doc files and no docs site |
| `flatted` | npm | 462 | 2 doc files and no docs site |
| `reflect-metadata` | npm | 464 | 2 doc files and no docs site |
| `fast-json-stable-stringify` | npm | 465 | a fork |
| `micromatch` | npm | 469 | 1 doc files and no docs site |
| `eventemitter3` | npm | 494 | 0 doc files and no docs site |
| `fast-glob` | npm | 496 | 0 doc files and no docs site |
| `diff` | npm | 498 | 2 doc files and no docs site |
| `@eslint-community/eslint-utils` | npm | 505 | a fork |
| `tapable` | npm | 509 | 0 doc files and no docs site |
| `gh-pages` | npm | 518 | 0 doc files and no docs site |
| `vue-tsc` | npm | 524 | 3 doc files and no docs site |
| `copy-webpack-plugin` | npm | 525 | archived or private |
| `eslint-loader` | npm | 531 | archived or private |
| `source-map-support` | npm | 537 | 0 doc files and no docs site |
| `@eslint-community/regexpp` | npm | 543 | a fork |
| `jsonfile` | npm | 545 | 0 doc files and no docs site |
| `colors` | npm | 560 | licence NOASSERTION is not one context9 indexes |
| `fastq` | npm | 561 | 2 doc files and no docs site |
| `supertest` | npm | 564 | 0 doc files and no docs site |
| `should` | npm | 575 | archived or private |
| `deep-is` | npm | 576 | a fork |
| `date-fns` | npm | 586 | licence none is not one context9 indexes |
| `terser-webpack-plugin` | npm | 588 | 0 doc files and no docs site |
| `uglify-js` | npm | 590 | licence NOASSERTION is not one context9 indexes |
| `del` | npm | 602 | 0 doc files and no docs site |
| `json-stable-stringify-without-jsonify` | npm | 605 | a fork |
| `standard-version` | npm | 606 | 0 doc files and no docs site |
| `winston` | npm | 608 | 8 doc files and no docs site |
| `lucide-react` | npm | 622 | licence NOASSERTION is not one context9 indexes |
| `clean-webpack-plugin` | npm | 629 | archived or private |
| `kleur` | npm | 635 | 0 doc files and no docs site |
| `ee-first` | npm | 637 | archived or private |
| `webpack-bundle-analyzer` | npm | 640 | 1 doc files and no docs site |
| `why-is-node-running` | npm | 647 | 0 doc files and no docs site |
| `dequal` | npm | 651 | 0 doc files and no docs site |
| `tslint-config-prettier` | npm | 656 | 1 doc files and no docs site |
| `cosmiconfig` | npm | 677 | 1 doc files and no docs site |
| `sinon-chai` | npm | 681 | licence NOASSERTION is not one context9 indexes |
| `retry` | npm | 682 | licence NOASSERTION is not one context9 indexes |
| `marked` | npm | 687 | licence NOASSERTION is not one context9 indexes |
| `uglifyjs-webpack-plugin` | npm | 689 | archived or private |
| `postcss-import` | npm | 696 | 0 doc files and no docs site |
| `saxes` | npm | 701 | archived or private |
| `optimize-css-assets-webpack-plugin` | npm | 717 | 0 doc files and no docs site |
| `gulp-uglify` | npm | 721 | 0 doc files and no docs site |
| `karma-mocha` | npm | 727 | archived or private |
| `doctrine` | npm | 748 | archived or private |
| `codecov` | npm | 749 | archived or private |
| `eslint-plugin-flowtype` | npm | 758 | licence NOASSERTION is not one context9 indexes |
| `random-words` | npm | 760 | archived or private |
| `eslint-plugin-jsdoc` | npm | 766 | licence NOASSERTION is not one context9 indexes |
| `tsconfig-paths` | npm | 777 | 0 doc files and no docs site |
| `terser` | npm | 787 | licence NOASSERTION is not one context9 indexes |
| `@storybook/testing-library` | npm | 789 | archived or private |
| `json-parse-even-better-errors` | npm | 790 | a fork |
| `chai-as-promised` | npm | 791 | 0 doc files and no docs site |
| `ejs` | npm | 793 | 8 doc files and no docs site |
| `crypto-js` | npm | 798 | licence NOASSERTION is not one context9 indexes |
| `through2` | npm | 800 | 0 doc files and no docs site |
| `json-buffer` | npm | 801 | archived or private |
| `xmlchars` | npm | 805 | archived or private |
| `prompts` | npm | 806 | 0 doc files and no docs site |
| `np` | npm | 808 | 0 doc files and no docs site |
| `eslint-plugin-n` | npm | 828 | a fork |
| `size-limit` | npm | 830 | 0 doc files and no docs site |
| `happy-dom` | npm | 836 | 4 doc files and no docs site |
| `npm` | npm | 842 | licence NOASSERTION is not one context9 indexes |
| `c8` | npm | 846 | 2 doc files and no docs site |
| `gulp-util` | npm | 848 | archived or private |
| `deepmerge` | npm | 850 | 0 doc files and no docs site |
| `shx` | npm | 856 | 2 doc files and no docs site |
| `globby` | npm | 867 | 0 doc files and no docs site |
| `raw-loader` | npm | 869 | archived or private |
| `aws-sdk` | npm | 876 | archived or private |
| `webpack-node-externals` | npm | 878 | 0 doc files and no docs site |
| `xtend` | npm | 879 | archived or private |
| `regenerator-runtime` | npm | 881 | archived or private |
| `figlet` | npm | 883 | 0 doc files and no docs site |
| `viem` | npm | 889 | licence NOASSERTION is not one context9 indexes |
| `gulp-sourcemaps` | npm | 891 | 0 doc files and no docs site |
| `nock` | npm | 893 | 9 doc files and no docs site |
| `react-native-builder-bob` | npm | 913 | licence none is not one context9 indexes |
| `vue-style-loader` | npm | 920 | a fork |
| `sprintf-js` | npm | 933 | 1 doc files and no docs site |
| `@clack/prompts` | npm | 937 | licence NOASSERTION is not one context9 indexes |
| `gulp-sass` | npm | 942 | 1 doc files and no docs site |
| `json-loader` | npm | 947 | archived or private |
| `sax` | npm | 948 | licence BlueOak-1.0.0 is not one context9 indexes |
| `protobufjs` | npm | 952 | licence NOASSERTION is not one context9 indexes |
| `events` | npm | 954 | 1 doc files and no docs site |
| `pre-commit` | npm | 959 | 0 doc files and no docs site |
| `codelyzer` | npm | 960 | 9 doc files and no docs site |
| `eslint-plugin-simple-import-sort` | npm | 966 | 0 doc files and no docs site |
| `stylelint-config-standard` | npm | 976 | 0 doc files and no docs site |
| `xo` | npm | 977 | 2 doc files and no docs site |
| `arg` | npm | 978 | 0 doc files and no docs site |
| `@stencil/core` | npm | 979 | licence NOASSERTION is not one context9 indexes |
| `karma-phantomjs-launcher` | npm | 989 | archived or private |
| `react-icons` | npm | 998 | licence NOASSERTION is not one context9 indexes |
| `path-is-absolute` | npm | 999 | archived or private |
| `html-loader` | npm | 1002 | archived or private |
| `pretty-quick` | npm | 1006 | 0 doc files and no docs site |
| `@csstools/css-tokenizer` | npm | 1009 | licence MIT-0 is not one context9 indexes |
| `babel-plugin-module-resolver` | npm | 1012 | 1 doc files and no docs site |
| `http-server` | npm | 1020 | 2 doc files and no docs site |
| `protractor` | npm | 1027 | archived or private |
| `eslint-plugin-babel` | npm | 1035 | archived or private |
| `webpack-dev-middleware` | npm | 1064 | 2 doc files and no docs site |
| `babel-plugin-import` | npm | 1073 | licence none is not one context9 indexes |
| `vite-tsconfig-paths` | npm | 1075 | 3 doc files and no docs site |
| `microbundle` | npm | 1081 | 1 doc files and no docs site |
| `cli-spinners` | npm | 1086 | 0 doc files and no docs site |
| `es6-promise` | npm | 1087 | 0 doc files and no docs site |
| `q` | npm | 1095 | archived or private |
| `source-map-loader` | npm | 1097 | archived or private |
| `joi` | npm | 1101 | licence NOASSERTION is not one context9 indexes |
| `nodemailer` | npm | 1103 | licence NOASSERTION is not one context9 indexes |
| `babelify` | npm | 1114 | 0 doc files and no docs site |
| `pify` | npm | 1117 | 0 doc files and no docs site |
| `@isaacs/cliui` | npm | 1124 | a fork |
| `rollup-plugin-replace` | npm | 1125 | archived or private |
| `tap` | npm | 1127 | licence NOASSERTION is not one context9 indexes |
| `tsc-alias` | npm | 1129 | 1 doc files and no docs site |
| `xml2js` | npm | 1143 | 1 doc files and no docs site |
| `eslint-config-airbnb-typescript` | npm | 1147 | archived or private |
| `colorette` | npm | 1153 | 0 doc files and no docs site |
| `node-domexception` | npm | 1155 | archived or private |
| `co` | npm | 1158 | 0 doc files and no docs site |
| `cookie-parser` | npm | 1166 | 0 doc files and no docs site |
| `rollup-plugin-json` | npm | 1167 | archived or private |
| `friendly-errors-webpack-plugin` | npm | 1172 | archived or private |
| `@bcoe/v8-coverage` | npm | 1177 | a fork |
| `cookie-session` | npm | 1178 | 0 doc files and no docs site |
| `webpack-hot-middleware` | npm | 1182 | archived or private |
| `boxen` | npm | 1193 | 0 doc files and no docs site |
| `esm` | npm | 1199 | archived or private |
| `svelte-check` | npm | 1201 | 8 doc files and no docs site |
| `@anthropic-ai/sdk` | npm | 1204 | 9 doc files and no docs site |
| `morgan` | npm | 1206 | 0 doc files and no docs site |
| `js-cookie` | npm | 1218 | 4 doc files and no docs site |
| `ioredis` | npm | 1224 | 3 doc files and no docs site |
| `expect.js` | npm | 1226 | licence none is not one context9 indexes |
| `sqlite3` | npm | 1228 | archived or private |
| `whatwg-fetch` | npm | 1239 | 3 doc files and no docs site |
| `tiny-invariant` | npm | 1240 | 0 doc files and no docs site |
| `ai` | npm | 1243 | licence NOASSERTION is not one context9 indexes |
| `compression` | npm | 1248 | 0 doc files and no docs site |
| `n8n-workflow` | npm | 1250 | licence NOASSERTION is not one context9 indexes |
| `eventsource` | npm | 1251 | 4 doc files and no docs site |
| `rollup-plugin-visualizer` | npm | 1273 | 6 doc files and no docs site |
| `unbuild` | npm | 1277 | 0 doc files and no docs site |
| `@fortawesome/fontawesome-free` | npm | 1282 | licence NOASSERTION is not one context9 indexes |
| `@protobufjs/eventemitter` | npm | 1283 | licence NOASSERTION is not one context9 indexes |
| `istanbul-lib-instrument` | npm | 1290 | licence none is not one context9 indexes |
| `jszip` | npm | 1295 | licence NOASSERTION is not one context9 indexes |
| `proxyquire` | npm | 1311 | 0 doc files and no docs site |
| `dompurify` | npm | 1312 | 3 doc files and no docs site |
| `awesome-typescript-loader` | npm | 1317 | archived or private |
| `ink` | npm | 1319 | 1 doc files and no docs site |
| `bowser` | npm | 1320 | licence NOASSERTION is not one context9 indexes |
| `babel-plugin-transform-vue-jsx` | npm | 1321 | licence none is not one context9 indexes |
| `@microsoft/api-extractor` | npm | 1329 | licence NOASSERTION is not one context9 indexes |
| `mysql` | npm | 1331 | 0 doc files and no docs site |
| `@sentry/core` | npm | 1334 | licence NOASSERTION is not one context9 indexes |
| `query-string` | npm | 1338 | 0 doc files and no docs site |
| `postcss-flexbugs-fixes` | npm | 1342 | archived or private |
| `ts-node-dev` | npm | 1345 | archived or private |
| `react-transition-group` | npm | 1355 | licence NOASSERTION is not one context9 indexes |
| `@sindresorhus/is` | npm | 1358 | 2 doc files and no docs site |
| `node-notifier` | npm | 1369 | 3 doc files and no docs site |
| `loader-utils` | npm | 1390 | archived or private |
| `symbol-tree` | npm | 1391 | archived or private |
| `web3` | npm | 1392 | archived or private |
| `bcrypt` | npm | 1396 | 2 doc files and no docs site |
| `request-promise` | npm | 1402 | 1 doc files and no docs site |
| `gulp-plumber` | npm | 1404 | archived or private |
| `zod-to-json-schema` | npm | 1416 | archived or private |
| `meow` | npm | 1426 | 0 doc files and no docs site |
| `isomorphic-fetch` | npm | 1430 | 0 doc files and no docs site |
| `@sveltejs/vite-plugin-svelte` | npm | 1434 | 6 doc files and no docs site |
| `whatwg-encoding` | npm | 1437 | archived or private |
| `firebase` | npm | 1438 | licence NOASSERTION is not one context9 indexes |
| `qrcode` | npm | 1441 | 2 doc files and no docs site |
| `redux-thunk` | npm | 1461 | 1 doc files and no docs site |
| `hardhat` | npm | 1465 | licence NOASSERTION is not one context9 indexes |
| `phantomjs-prebuilt` | npm | 1467 | archived or private |
| `@alloc/quick-lru` | npm | 1472 | a fork |
| `p-map` | npm | 1477 | 0 doc files and no docs site |
| `webpack-manifest-plugin` | npm | 1479 | 0 doc files and no docs site |
| `ast-types` | npm | 1481 | 0 doc files and no docs site |
| `yup` | npm | 1487 | 1 doc files and no docs site |
| `karma-cli` | npm | 1491 | archived or private |
| `cross-fetch` | npm | 1492 | 1 doc files and no docs site |
| `multer` | npm | 1522 | 1 doc files and no docs site |
| `bun-types` | npm | 1524 | licence NOASSERTION is not one context9 indexes |
| `bn.js` | npm | 1526 | 0 doc files and no docs site |
| `class-validator` | npm | 1528 | 2 doc files and no docs site |
| `node-nats-streaming` | npm | 1545 | archived or private |
| `prompt` | npm | 1562 | 0 doc files and no docs site |
| `pino-pretty` | npm | 1566 | 2 doc files and no docs site |
| `cssstyle` | npm | 1569 | archived or private |
| `file-saver` | npm | 1573 | licence NOASSERTION is not one context9 indexes |
| `detect-node-es` | npm | 1590 | a fork |
| `css-minimizer-webpack-plugin` | npm | 1592 | archived or private |
| `object-hash` | npm | 1607 | 0 doc files and no docs site |
| `pug` | npm | 1612 | licence none is not one context9 indexes |
| `dedent` | npm | 1619 | 0 doc files and no docs site |
| `setimmediate` | npm | 1627 | 0 doc files and no docs site |
| `magicast` | npm | 1655 | 0 doc files and no docs site |
| `@adobe/css-tools` | npm | 1671 | a fork |
| `eslint-config-google` | npm | 1682 | archived or private |
| `class-transformer` | npm | 1700 | 3 doc files and no docs site |
| `karma-sinon-chai` | npm | 1713 | a fork |
| `node-int64` | npm | 1728 | archived or private |
| `progress` | npm | 1774 | 0 doc files and no docs site |
| `validator` | npm | 1782 | 4 doc files and no docs site |
| `numpy` | pypi | 4 | licence NOASSERTION is not one context9 indexes |
| `certifi` | pypi | 7 | licence NOASSERTION is not one context9 indexes |
| `cryptography` | pypi | 16 | licence NOASSERTION is not one context9 indexes |
| `mypy` | pypi | 18 | licence NOASSERTION is not one context9 indexes |
| `matplotlib` | pypi | 20 | licence none is not one context9 indexes |
| `python-dateutil` | pypi | 23 | licence NOASSERTION is not one context9 indexes |
| `pycparser` | pypi | 25 | licence NOASSERTION is not one context9 indexes |
| `tqdm` | pypi | 31 | licence NOASSERTION is not one context9 indexes |
| `pillow` | pypi | 32 | licence NOASSERTION is not one context9 indexes |
| `torch` | pypi | 37 | licence NOASSERTION is not one context9 indexes |
| `flake8` | pypi | 49 | licence NOASSERTION is not one context9 indexes |
| `sphinx` | pypi | 51 | licence NOASSERTION is not one context9 indexes |
| `protobuf` | pypi | 56 | no GitHub repository in its metadata |
| `beautifulsoup4` | pypi | 63 | no GitHub repository in its metadata |
| `odoo` | pypi | 67 | no GitHub repository in its metadata |
| `openpyxl` | pypi | 81 | no GitHub repository in its metadata |
| `networkx` | pypi | 95 | licence NOASSERTION is not one context9 indexes |
| `opencv-python` | pypi | 101 | 1 doc files and no docs site |
| `colorama` | pypi | 108 | 2 doc files and no docs site |
| `pyasn1` | pypi | 119 | a fork |
| `tabulate` | pypi | 132 | 0 doc files and no docs site |
| `greenlet` | pypi | 141 | licence NOASSERTION is not one context9 indexes |
| `pyasn1-modules` | pypi | 147 | a fork |
| `tiktoken` | pypi | 150 | 0 doc files and no docs site |
| `toml` | pypi | 152 | 1 doc files and no docs site |
| `hypothesis` | pypi | 154 | licence NOASSERTION is not one context9 indexes |
| `psycopg2-binary` | pypi | 163 | licence NOASSERTION is not one context9 indexes |
| `scikit-image` | pypi | 165 | licence NOASSERTION is not one context9 indexes |
| `types-pyyaml` | pypi | 167 | licence NOASSERTION is not one context9 indexes |
| `keyring` | pypi | 170 | licence none is not one context9 indexes |
| `aiofiles` | pypi | 175 | 0 doc files and no docs site |
| `dnspython` | pypi | 178 | licence NOASSERTION is not one context9 indexes |
| `orjson` | pypi | 186 | 0 doc files and no docs site |
| `uvloop` | pypi | 188 | 4 doc files and no docs site |
| `pypdf` | pypi | 196 | licence NOASSERTION is not one context9 indexes |
| `httptools` | pypi | 197 | 0 doc files and no docs site |
| `litellm` | pypi | 205 | licence NOASSERTION is not one context9 indexes |
| `sortedcontainers` | pypi | 216 | licence NOASSERTION is not one context9 indexes |
| `structlog` | pypi | 217 | licence NOASSERTION is not one context9 indexes |
| `pycryptodome` | pypi | 219 | licence NOASSERTION is not one context9 indexes |
| `sympy` | pypi | 221 | licence NOASSERTION is not one context9 indexes |
| `msgpack` | pypi | 226 | licence NOASSERTION is not one context9 indexes |
| `cloudpickle` | pypi | 231 | licence NOASSERTION is not one context9 indexes |
| `asyncpg` | pypi | 239 | 6 doc files and no docs site |
| `email-validator` | pypi | 251 | licence Unlicense is not one context9 indexes |
| `requests-toolbelt` | pypi | 253 | licence NOASSERTION is not one context9 indexes |
| `pyserial` | pypi | 260 | licence NOASSERTION is not one context9 indexes |
| `nodeenv` | pypi | 273 | licence NOASSERTION is not one context9 indexes |
| `pyperclip` | pypi | 277 | 2 doc files and no docs site |
| `pywin32` | pypi | 279 | licence none is not one context9 indexes |
| `rsa` | pypi | 280 | archived or private |
| `chardet` | pypi | 297 | licence 0BSD is not one context9 indexes |
| `bcrypt` | pypi | 303 | 0 doc files and no docs site |
| `google-generativeai` | pypi | 316 | archived or private |
| `djangorestframework` | pypi | 319 | licence NOASSERTION is not one context9 indexes |
| `langchain-community` | pypi | 322 | archived or private |
| `responses` | pypi | 326 | 0 doc files and no docs site |
| `typeguard` | pypi | 331 | licence NOASSERTION is not one context9 indexes |
| `dill` | pypi | 333 | licence NOASSERTION is not one context9 indexes |
| `biopython` | pypi | 334 | licence NOASSERTION is not one context9 indexes |
| `ollama` | pypi | 345 | 1 doc files and no docs site |
| `pip-audit` | pypi | 347 | 1 doc files and no docs site |
| `webencodings` | pypi | 351 | a fork |
| `appdirs` | pypi | 356 | 1 doc files and no docs site |
| `backoff` | pypi | 360 | archived or private |
| `pytest-django` | pypi | 363 | licence NOASSERTION is not one context9 indexes |
| `pygame` | pypi | 370 | licence none is not one context9 indexes |
| `nest-asyncio` | pypi | 374 | archived or private |
| `smmap` | pypi | 376 | archived or private |
| `gunicorn` | pypi | 378 | licence NOASSERTION is not one context9 indexes |
| `gitdb` | pypi | 380 | archived or private |
| `pexpect` | pypi | 382 | licence NOASSERTION is not one context9 indexes |
| `rasterio` | pypi | 392 | licence NOASSERTION is not one context9 indexes |
| `xmltodict` | pypi | 399 | 3 doc files and no docs site |
| `asyncio` | pypi | 401 | archived or private |
| `pymdown-extensions` | pypi | 408 | licence NOASSERTION is not one context9 indexes |
| `brotli` | pypi | 409 | 3 doc files and no docs site |
| `pyinstaller` | pypi | 410 | licence NOASSERTION is not one context9 indexes |
| `argparse` | pypi | 413 | archived or private |
| `jedi` | pypi | 418 | licence NOASSERTION is not one context9 indexes |
| `async-timeout` | pypi | 424 | archived or private |
| `pytesseract` | pypi | 425 | 0 doc files and no docs site |
| `prettytable` | pypi | 435 | licence NOASSERTION is not one context9 indexes |
| `fire` | pypi | 439 | licence NOASSERTION is not one context9 indexes |
| `celery` | pypi | 445 | licence NOASSERTION is not one context9 indexes |
| `pypdf2` | pypi | 449 | licence NOASSERTION is not one context9 indexes |
| `yt-dlp` | pypi | 454 | licence Unlicense is not one context9 indexes |
| `debugpy` | pypi | 458 | licence NOASSERTION is not one context9 indexes |
| `typing` | pypi | 461 | licence NOASSERTION is not one context9 indexes |
| `pdfplumber` | pypi | 472 | 4 doc files and no docs site |
| `qrcode` | pypi | 488 | licence NOASSERTION is not one context9 indexes |
| `awscli` | pypi | 496 | licence NOASSERTION is not one context9 indexes |
| `paho-mqtt` | pypi | 506 | licence NOASSERTION is not one context9 indexes |
| `markdownify` | pypi | 516 | 0 doc files and no docs site |
| `python-slugify` | pypi | 522 | 6 doc files and no docs site |
| `syn` | crates | 3 | 0 doc files and no docs site |
| `serde_json` | crates | 4 | 1 doc files and no docs site |
| `bitflags` | crates | 7 | 4 doc files and no docs site |
| `thiserror` | crates | 8 | 0 doc files and no docs site |
| `rand_core` | crates | 9 | 1 doc files and no docs site |
| `anyhow` | crates | 10 | 0 doc files and no docs site |
| `quote` | crates | 17 | 0 doc files and no docs site |
| `chrono` | crates | 18 | licence NOASSERTION is not one context9 indexes |
| `windows-sys` | crates | 20 | 7 doc files and no docs site |
| `async-trait` | crates | 26 | 0 doc files and no docs site |
| `sha2` | crates | 28 | licence none is not one context9 indexes |
| `cfg-if` | crates | 29 | archived or private |
| `memchr` | crates | 31 | licence Unlicense is not one context9 indexes |
| `uuid` | crates | 32 | licence NOASSERTION is not one context9 indexes |
| `bytes` | crates | 40 | 1 doc files and no docs site |
| `once_cell` | crates | 45 | 0 doc files and no docs site |
| `lazy_static` | crates | 48 | archived or private |
| `rayon` | crates | 52 | 2 doc files and no docs site |
| `dirs` | crates | 58 | no GitHub repository in its metadata |
| `rustix` | crates | 59 | licence NOASSERTION is not one context9 indexes |
| `aho-corasick` | crates | 62 | licence Unlicense is not one context9 indexes |
| `http` | crates | 63 | 0 doc files and no docs site |
| `parking_lot` | crates | 67 | 0 doc files and no docs site |
| `crossterm` | crates | 69 | 2 doc files and no docs site |
| `serde_yaml` | crates | 71 | archived or private |
| `image` | crates | 72 | 2 doc files and no docs site |
| `mio` | crates | 77 | 0 doc files and no docs site |
| `walkdir` | crates | 78 | licence Unlicense is not one context9 indexes |
| `colored` | crates | 82 | 0 doc files and no docs site |
| `rustls` | crates | 86 | licence NOASSERTION is not one context9 indexes |
| `winnow` | crates | 87 | licence NOASSERTION is not one context9 indexes |
| `bincode` | crates | 92 | archived or private |
| `rusqlite` | crates | 94 | 3 doc files and no docs site |
| `pretty_assertions` | crates | 99 | 0 doc files and no docs site |
| `indicatif` | crates | 103 | 2 doc files and no docs site |
| `ureq` | crates | 105 | 2 doc files and no docs site |
| `prost` | crates | 107 | 2 doc files and no docs site |
| `strum` | crates | 111 | 0 doc files and no docs site |
| `byteorder` | crates | 112 | licence Unlicense is not one context9 indexes |
| `dashmap` | crates | 121 | 0 doc files and no docs site |
| `blake3` | crates | 123 | 3 doc files and no docs site |
| `crossbeam-utils` | crates | 134 | 0 doc files and no docs site |
| `nix` | crates | 135 | 3 doc files and no docs site |
| `tokio-tungstenite` | crates | 139 | 0 doc files and no docs site |
| `tower-http` | crates | 147 | licence none is not one context9 indexes |
| `ed25519-dalek` | crates | 148 | licence NOASSERTION is not one context9 indexes |
| `rstest` | crates | 154 | 6 doc files and no docs site |
| `csv` | crates | 156 | licence Unlicense is not one context9 indexes |
| `structopt` | crates | 160 | licence NOASSERTION is not one context9 indexes |
| `paste` | crates | 162 | archived or private |
| `notify` | crates | 166 | licence none is not one context9 indexes |
| `trybuild` | crates | 169 | 0 doc files and no docs site |
| `directories` | crates | 171 | archived or private |
| `quick-xml` | crates | 181 | 3 doc files and no docs site |
| `h2` | crates | 184 | 1 doc files and no docs site |
| `ignore` | crates | 186 | licence Unlicense is not one context9 indexes |
| `darling_core` | crates | 191 | 0 doc files and no docs site |
| `jiff` | crates | 192 | licence Unlicense is not one context9 indexes |
| `urlencoding` | crates | 194 | a fork |
| `failure` | crates | 201 | archived or private |
| `memmap2` | crates | 205 | a fork |
| `ring` | crates | 208 | licence NOASSERTION is not one context9 indexes |
| `dotenvy` | crates | 213 | 1 doc files and no docs site |
| `rmcp` | crates | 219 | licence NOASSERTION is not one context9 indexes |
| `ahash` | crates | 222 | 1 doc files and no docs site |
| `dialoguer` | crates | 223 | 0 doc files and no docs site |
| `num` | crates | 227 | 1 doc files and no docs site |
| `console` | crates | 231 | 0 doc files and no docs site |
| `tinystr` | crates | 236 | licence NOASSERTION is not one context9 indexes |
| `sysinfo` | crates | 241 | 7 doc files and no docs site |
| `winapi` | crates | 245 | 2 doc files and no docs site |
| `openssl` | crates | 253 | licence none is not one context9 indexes |
| `arc-swap` | crates | 255 | 0 doc files and no docs site |
| `color-eyre` | crates | 260 | 1 doc files and no docs site |
| `jsonwebtoken` | crates | 268 | 0 doc files and no docs site |
| `phf_shared` | crates | 281 | 1 doc files and no docs site |
| `utoipa` | crates | 283 | 0 doc files and no docs site |
| `rmp-serde` | crates | 294 | 0 doc files and no docs site |
| `embedded-hal` | crates | 307 | 4 doc files and no docs site |
| `redis` | crates | 325 | licence NOASSERTION is not one context9 indexes |
| `glam` | crates | 327 | 5 doc files and no docs site |
| `quickcheck` | crates | 331 | licence Unlicense is not one context9 indexes |
| `rustls-pemfile` | crates | 337 | archived or private |
| `adler2` | crates | 339 | a fork |
| `objc2` | crates | 346 | licence NOASSERTION is not one context9 indexes |
| `pin-utils` | crates | 347 | archived or private |
| `console_error_panic_hook` | crates | 357 | archived or private |
| `humantime` | crates | 362 | archived or private |
| `mockall` | crates | 377 | 0 doc files and no docs site |
| `inventory` | crates | 387 | 0 doc files and no docs site |
| `nu-ansi-term` | crates | 391 | a fork |
| `metrics` | crates | 395 | 2 doc files and no docs site |
| `cortex-m` | crates | 402 | 1 doc files and no docs site |
| `tempdir` | crates | 417 | archived or private |
| `rustyline` | crates | 419 | 7 doc files and no docs site |
| `chrono-tz` | crates | 423 | archived or private |
| `heapless` | crates | 430 | 1 doc files and no docs site |
| `comfy-table` | crates | 449 | 2 doc files and no docs site |
| `core-foundation` | crates | 455 | licence NOASSERTION is not one context9 indexes |
| `flume` | crates | 467 | 0 doc files and no docs site |
| `bstr` | crates | 479 | licence NOASSERTION is not one context9 indexes |
| `error-chain` | crates | 492 | archived or private |
| `rustc-serialize` | crates | 495 | archived or private |
| `prometheus` | crates | 501 | 2 doc files and no docs site |
| `tokio-postgres` | crates | 515 | 0 doc files and no docs site |
| `quinn-proto` | crates | 518 | 8 doc files and no docs site |
| `resvg` | crates | 523 | 4 doc files and no docs site |
| `tungstenite` | crates | 550 | 0 doc files and no docs site |
| `smol` | crates | 551 | 1 doc files and no docs site |
| `handlebars` | crates | 552 | 0 doc files and no docs site |
| `dirs-sys` | crates | 553 | archived or private |
| `tabled` | crates | 581 | 0 doc files and no docs site |
| `cpal` | crates | 586 | 4 doc files and no docs site |
| `wit-bindgen` | crates | 588 | 7 doc files and no docs site |
| `moka` | crates | 599 | 2 doc files and no docs site |
| `validator` | crates | 601 | 0 doc files and no docs site |
| `tiny_http` | crates | 603 | 0 doc files and no docs site |
| `portable-pty` | crates | 612 | licence NOASSERTION is not one context9 indexes |
| `unsafe-libyaml` | crates | 632 | archived or private |
| `bitcoin` | crates | 642 | licence CC0-1.0 is not one context9 indexes |
| `loom` | crates | 645 | 0 doc files and no docs site |
| `serde_test` | crates | 652 | archived or private |
| `secp256k1` | crates | 655 | archived or private |
| `tiny-skia` | crates | 665 | 0 doc files and no docs site |
| `rodio` | crates | 671 | 7 doc files and no docs site |
| `slotmap` | crates | 676 | licence Zlib is not one context9 indexes |
| `serde_cbor` | crates | 679 | archived or private |
| `rocket` | crates | 687 | licence NOASSERTION is not one context9 indexes |
| `tap` | crates | 693 | a fork |
| `sp-core` | crates | 694 | licence none is not one context9 indexes |
| `wasmparser` | crates | 697 | 7 doc files and no docs site |
| `utf-8` | crates | 709 | archived or private |
| `prettytable-rs` | crates | 728 | 0 doc files and no docs site |
| `sled` | crates | 738 | 6 doc files and no docs site |
| `hickory-resolver` | crates | 753 | licence NOASSERTION is not one context9 indexes |
| `google-apis-common` | crates | 755 | licence NOASSERTION is not one context9 indexes |
| `argh` | crates | 767 | 2 doc files and no docs site |
| `mlua` | crates | 772 | licence NOASSERTION is not one context9 indexes |
| `solana-client` | crates | 776 | a fork |
| `serde_yml` | crates | 782 | archived or private |
| `option-ext` | crates | 785 | archived or private |
| `tikv-jemallocator` | crates | 787 | a fork |
| `typed-builder` | crates | 800 | 0 doc files and no docs site |
| `rust-crypto` | crates | 808 | 0 doc files and no docs site |
| `new_debug_unreachable` | crates | 809 | a fork |
| `adler` | crates | 815 | archived or private |
| `notify-rust` | crates | 816 | 1 doc files and no docs site |
| `ts-rs` | crates | 822 | 1 doc files and no docs site |
| `r2d2` | crates | 824 | 0 doc files and no docs site |
| `num-bigint-dig` | crates | 828 | a fork |
| `symphonia` | crates | 830 | 4 doc files and no docs site |
| `cbindgen` | crates | 832 | 3 doc files and no docs site |
| `fs4` | crates | 834 | a fork |
| `slog` | crates | 836 | 0 doc files and no docs site |
| `sqlparser` | crates | 841 | 5 doc files and no docs site |
| `html5ever` | crates | 846 | licence NOASSERTION is not one context9 indexes |
| `fuzzy-matcher` | crates | 856 | archived or private |
| `tui` | crates | 869 | archived or private |
| `lopdf` | crates | 893 | 0 doc files and no docs site |
| `geo` | crates | 897 | licence NOASSERTION is not one context9 indexes |
| `kurbo` | crates | 900 | 0 doc files and no docs site |
| `log4rs` | crates | 901 | 1 doc files and no docs site |
| `wayland-client` | crates | 910 | 2 doc files and no docs site |
| `oauth2` | crates | 917 | 1 doc files and no docs site |
| `rocksdb` | crates | 928 | 3 doc files and no docs site |
| `xml-rs` | crates | 940 | a fork |
| `Inflector` | crates | 960 | archived or private |
| `ash` | crates | 963 | 0 doc files and no docs site |
| `goblin` | crates | 969 | 1 doc files and no docs site |
| `numpy` | crates | 973 | 0 doc files and no docs site |
| `pprof` | crates | 975 | 0 doc files and no docs site |
| `tower-lsp` | crates | 981 | 3 doc files and no docs site |
| `dhat` | crates | 983 | 1 doc files and no docs site |
| `rusoto_core` | crates | 986 | 5 doc files and no docs site |
| `calamine` | crates | 994 | 1 doc files and no docs site |
| `ropey` | crates | 996 | 1 doc files and no docs site |
| `cudarc` | crates | 1002 | 0 doc files and no docs site |
| `actix` | crates | 1008 | 2 doc files and no docs site |
| `expect-test` | crates | 1017 | archived or private |
| `matches` | crates | 1024 | archived or private |
| `async-nats` | crates | 1032 | 5 doc files and no docs site |
| `bollard` | crates | 1036 | 1 doc files and no docs site |
| `deadpool` | crates | 1039 | 0 doc files and no docs site |
| `comrak` | crates | 1053 | licence NOASSERTION is not one context9 indexes |
| `codespan-reporting` | crates | 1055 | 2 doc files and no docs site |
| `ariadne` | crates | 1056 | archived or private |
| `yaml-rust2` | crates | 1061 | a fork |
| `peg` | crates | 1090 | 0 doc files and no docs site |
| `docopt` | crates | 1097 | archived or private |
| `proc-macro-error-attr2` | crates | 1102 | archived or private |
| `rdkafka` | crates | 1108 | 2 doc files and no docs site |
| `typetag` | crates | 1128 | 0 doc files and no docs site |
| `age` | crates | 1137 | 2 doc files and no docs site |
| `proc-macro-hack` | crates | 1138 | archived or private |
| `confy` | crates | 1143 | licence NOASSERTION is not one context9 indexes |
| `nucleo-matcher` | crates | 1157 | 0 doc files and no docs site |
| `glutin` | crates | 1183 | 0 doc files and no docs site |
| `workspace-hack` | crates | 1188 | archived or private |
| `octocrab` | crates | 1197 | licence NOASSERTION is not one context9 indexes |
| `duckdb` | crates | 1208 | 3 doc files and no docs site |
| `sdl2` | crates | 1212 | 0 doc files and no docs site |
| `embedded-graphics` | crates | 1215 | 5 doc files and no docs site |
| `rquickjs` | crates | 1227 | 1 doc files and no docs site |
| `nohash-hasher` | crates | 1243 | archived or private |
| `fontdue` | crates | 1259 | 0 doc files and no docs site |
| `duct` | crates | 1266 | 0 doc files and no docs site |
| `ethers` | crates | 1284 | archived or private |
| `im` | crates | 1285 | archived or private |
| `riscv` | crates | 1289 | 1 doc files and no docs site |
| `if-addrs` | crates | 1294 | a fork |
| `io-uring` | crates | 1303 | 0 doc files and no docs site |
| `simd-json` | crates | 1304 | 2 doc files and no docs site |
| `lz4` | crates | 1317 | a fork |
| `gpui` | crates | 1350 | licence NOASSERTION is not one context9 indexes |
| `wee_alloc` | crates | 1361 | archived or private |
| `rumqttc` | crates | 1364 | 5 doc files and no docs site |
| `term_size` | crates | 1394 | archived or private |
| `libsecp256k1` | crates | 1419 | archived or private |
| `oxrdf` | crates | 1427 | 8 doc files and no docs site |
| `termimad` | crates | 1444 | 0 doc files and no docs site |
| `psr/log` | packagist | 5 | 0 doc files and no docs site |
| `guzzlehttp/psr7` | packagist | 7 | a fork |
| `phpstan/phpstan` | packagist | 8 | no GitHub repository in its metadata |
| `squizlabs/php_codesniffer` | packagist | 12 | 0 doc files and no docs site |
| `psr/container` | packagist | 13 | 0 doc files and no docs site |
| `guzzlehttp/promises` | packagist | 32 | 7 doc files and no docs site |
| `psr/http-client` | packagist | 38 | 0 doc files and no docs site |
| `nunomaduro/collision` | packagist | 39 | 2 doc files and no docs site |
| `psr/event-dispatcher` | packagist | 42 | 0 doc files and no docs site |
| `roave/security-advisories` | packagist | 65 | 2 doc files and no docs site |
| `sebastian/diff` | packagist | 66 | 1 doc files and no docs site |
| `psr/simple-cache` | packagist | 68 | 0 doc files and no docs site |
| `egulias/email-validator` | packagist | 70 | 2 doc files and no docs site |
| `brick/math` | packagist | 72 | 0 doc files and no docs site |
| `composer/installers` | packagist | 73 | 1 doc files and no docs site |
| `phpunit/php-code-coverage` | packagist | 74 | 1 doc files and no docs site |
| `vlucas/phpdotenv` | packagist | 76 | 1 doc files and no docs site |
| `sebastian/comparator` | packagist | 77 | 1 doc files and no docs site |
| `sebastian/version` | packagist | 81 | 1 doc files and no docs site |
| `phpunit/php-file-iterator` | packagist | 85 | 1 doc files and no docs site |
| `sebastian/exporter` | packagist | 87 | 1 doc files and no docs site |
| `sebastian/recursion-context` | packagist | 88 | 1 doc files and no docs site |
| `phpunit/php-text-template` | packagist | 90 | 1 doc files and no docs site |
| `sebastian/global-state` | packagist | 92 | 1 doc files and no docs site |
| `phpunit/php-timer` | packagist | 93 | 1 doc files and no docs site |
| `sebastian/environment` | packagist | 94 | 1 doc files and no docs site |
| `fakerphp/faker` | packagist | 95 | a fork |
| `sebastian/object-enumerator` | packagist | 98 | 1 doc files and no docs site |
| `sebastian/object-reflector` | packagist | 99 | 1 doc files and no docs site |
| `fzaninotto/faker` | packagist | 100 | archived or private |
| `sebastian/type` | packagist | 103 | 1 doc files and no docs site |
| `sebastian/complexity` | packagist | 105 | 1 doc files and no docs site |
| `phar-io/manifest` | packagist | 109 | licence NOASSERTION is not one context9 indexes |
| `sebastian/cli-parser` | packagist | 111 | 1 doc files and no docs site |
| `nyholm/psr7` | packagist | 112 | 1 doc files and no docs site |
| `sebastian/lines-of-code` | packagist | 113 | 1 doc files and no docs site |
| `phpunit/php-invoker` | packagist | 115 | 1 doc files and no docs site |
| `ramsey/collection` | packagist | 117 | 3 doc files and no docs site |
| `myclabs/deep-copy` | packagist | 120 | 0 doc files and no docs site |
| `phpspec/phpspec` | packagist | 121 | licence NOASSERTION is not one context9 indexes |
| `dragonmantank/cron-expression` | packagist | 132 | a fork |
| `nette/utils` | packagist | 134 | licence NOASSERTION is not one context9 indexes |
| `ergebnis/composer-normalize` | packagist | 135 | 0 doc files and no docs site |
| `phpoption/phpoption` | packagist | 140 | 0 doc files and no docs site |
| `mikey179/vfsstream` | packagist | 142 | 1 doc files and no docs site |
| `ralouphie/getallheaders` | packagist | 147 | 0 doc files and no docs site |
| `nette/schema` | packagist | 149 | licence NOASSERTION is not one context9 indexes |
| `craftcms/cms` | packagist | 150 | licence NOASSERTION is not one context9 indexes |
| `predis/predis` | packagist | 152 | 5 doc files and no docs site |
| `tijsverkoyen/css-to-inline-styles` | packagist | 158 | 0 doc files and no docs site |
| `theseer/tokenizer` | packagist | 159 | licence NOASSERTION is not one context9 indexes |
| `firebase/php-jwt` | packagist | 170 | a fork |
| `nunomaduro/termwind` | packagist | 171 | 2 doc files and no docs site |
| `webmozart/assert` | packagist | 178 | 0 doc files and no docs site |
| `phpstan/phpdoc-parser` | packagist | 181 | 3 doc files and no docs site |
| `composer/semver` | packagist | 184 | 1 doc files and no docs site |
| `sebastian/phpcpd` | packagist | 190 | archived or private |
| `hamcrest/hamcrest-php` | packagist | 192 | licence NOASSERTION is not one context9 indexes |
| `phpdocumentor/reflection-common` | packagist | 194 | 0 doc files and no docs site |
| `phpdocumentor/type-resolver` | packagist | 196 | 4 doc files and no docs site |
| `phpdocumentor/reflection-docblock` | packagist | 203 | 9 doc files and no docs site |
| `psr/cache` | packagist | 206 | 0 doc files and no docs site |
| `mtdowling/jmespath.php` | packagist | 209 | 1 doc files and no docs site |
| `wp-coding-standards/wpcs` | packagist | 210 | 0 doc files and no docs site |
| `jean85/pretty-package-versions` | packagist | 213 | 0 doc files and no docs site |
| `masterminds/html5` | packagist | 219 | licence NOASSERTION is not one context9 indexes |
| `sebastian/code-unit-reverse-lookup` | packagist | 221 | 1 doc files and no docs site |
| `phpmailer/phpmailer` | packagist | 224 | 3 doc files and no docs site |
| `sebastian/code-unit` | packagist | 225 | 1 doc files and no docs site |
| `topthink/framework` | packagist | 226 | licence NOASSERTION is not one context9 indexes |
| `sensio/framework-extra-bundle` | packagist | 230 | archived or private |
| `composer/xdebug-handler` | packagist | 231 | 0 doc files and no docs site |
| `pimple/pimple` | packagist | 237 | 0 doc files and no docs site |
| `brianium/paratest` | packagist | 243 | 0 doc files and no docs site |
| `doctrine/common` | packagist | 244 | archived or private |
| `tracy/tracy` | packagist | 248 | licence NOASSERTION is not one context9 indexes |
| `bacon/bacon-qr-code` | packagist | 251 | 1 doc files and no docs site |
| `league/flysystem-aws-s3-v3` | packagist | 254 | 0 doc files and no docs site |
| `pragmarx/google2fa` | packagist | 257 | 5 doc files and no docs site |
| `evenement/evenement` | packagist | 259 | 3 doc files and no docs site |
| `sabberworm/php-css-parser` | packagist | 264 | 5 doc files and no docs site |
| `jakub-onderka/php-parallel-lint` | packagist | 265 | archived or private |
| `php-http/guzzle6-adapter` | packagist | 266 | archived or private |
| `org.jetbrains.kotlin:kotlin-stdlib` | maven | 1 | licence none is not one context9 indexes |
| `junit:junit` | maven | 2 | licence EPL-1.0 is not one context9 indexes |
| `com.fasterxml.jackson.core:jackson-databind` | maven | 7 | 2 doc files and no docs site |
| `ch.qos.logback:logback-classic` | maven | 8 | licence NOASSERTION is not one context9 indexes |
| `org.projectlombok:lombok` | maven | 9 | licence NOASSERTION is not one context9 indexes |
| `org.apache.commons:commons-lang3` | maven | 10 | no GitHub repository in its metadata |
| `commons-io:commons-io` | maven | 13 | no GitHub repository in its metadata |
| `org.junit.jupiter:junit-jupiter-api` | maven | 15 | licence EPL-2.0 is not one context9 indexes |
| `com.google.code.gson:gson` | maven | 18 | 4 doc files and no docs site |
| `com.fasterxml.jackson.core:jackson-core` | maven | 20 | 2 doc files and no docs site |
| `com.fasterxml.jackson.core:jackson-annotations` | maven | 21 | 1 doc files and no docs site |
| `javax.servlet:javax.servlet-api` | maven | 22 | archived or private |
| `com.google.code.findbugs:jsr305` | maven | 25 | no GitHub repository in its metadata |
| `log4j:log4j` | maven | 27 | no GitHub repository in its metadata |
| `org.apache.httpcomponents:httpclient` | maven | 29 | no GitHub repository in its metadata |
| `com.h2database:h2` | maven | 41 | licence NOASSERTION is not one context9 indexes |
| `commons-lang:commons-lang` | maven | 46 | no GitHub repository in its metadata |
| `commons-logging:commons-logging` | maven | 49 | no GitHub repository in its metadata |
| `javax.annotation:javax.annotation-api` | maven | 55 | archived or private |
| `javax.servlet:servlet-api` | maven | 58 | no GitHub repository in its metadata |
| `org.apache.maven:maven-plugin-api` | maven | 61 | no GitHub repository in its metadata |
| `com.google.protobuf:protobuf-java` | maven | 70 | licence NOASSERTION is not one context9 indexes |
| `mysql:mysql-connector-java` | maven | 71 | no GitHub repository in its metadata |
| `javax.inject:javax.inject` | maven | 73 | no GitHub repository in its metadata |
| `org.apache.maven.plugin-tools:maven-plugin-annotations` | maven | 80 | no GitHub repository in its metadata |
| `org.osgi:org.osgi.core` | maven | 81 | no GitHub repository in its metadata |
| `com.google.inject:guice` | maven | 85 | 1 doc files and no docs site |
| `javax.xml.bind:jaxb-api` | maven | 86 | archived or private |
| `commons-collections:commons-collections` | maven | 91 | no GitHub repository in its metadata |
| `commons-beanutils:commons-beanutils` | maven | 92 | no GitHub repository in its metadata |
| `org.yaml:snakeyaml` | maven | 93 | no GitHub repository in its metadata |
| `org.apache.maven:maven-core` | maven | 94 | no GitHub repository in its metadata |
| `org.apache.commons:commons-collections4` | maven | 96 | no GitHub repository in its metadata |
| `org.apache.httpcomponents:httpcore` | maven | 99 | no GitHub repository in its metadata |
| `org.json:json` | maven | 103 | licence NOASSERTION is not one context9 indexes |
| `org.powermock:powermock-module-junit4` | maven | 104 | 2 doc files and no docs site |
| `org.eclipse.jetty:jetty-server` | maven | 107 | licence NOASSERTION is not one context9 indexes |
| `org.reflections:reflections` | maven | 110 | licence WTFPL is not one context9 indexes |
| `com.typesafe:config` | maven | 115 | licence none is not one context9 indexes |
| `com.github.ben-manes.caffeine:caffeine` | maven | 118 | 2 doc files and no docs site |
| `org.javassist:javassist` | maven | 119 | licence NOASSERTION is not one context9 indexes |
| `org.hibernate:hibernate-core` | maven | 132 | 7 doc files and no docs site |
| `org.hibernate:hibernate-validator` | maven | 136 | 3 doc files and no docs site |
| `com.zaxxer:HikariCP` | maven | 137 | 2 doc files and no docs site |
| `org.checkerframework:checker-qual` | maven | 164 | licence NOASSERTION is not one context9 indexes |
| `com.fasterxml.jackson.module:jackson-module-kotlin` | maven | 167 | 3 doc files and no docs site |
| `org.jetbrains.kotlinx:kotlinx-datetime-jvm` | maven | 180 | 5 doc files and no docs site |
| `net.java.dev.jna:jna` | maven | 197 | licence NOASSERTION is not one context9 indexes |
| `org.jetbrains.kotlinx:atomicfu` | maven | 232 | licence NOASSERTION is not one context9 indexes |
| `cglib:cglib` | maven | 244 | 0 doc files and no docs site |
| `com.jayway.jsonpath:json-path` | maven | 251 | 0 doc files and no docs site |
| `org.glassfish.jersey.core:jersey-client` | maven | 253 | archived or private |
| `cn.hutool:hutool-all` | maven | 257 | licence MulanPSL-2.0 is not one context9 indexes |
| `javax:javaee-api` | maven | 272 | archived or private |
| `org.xerial:sqlite-jdbc` | maven | 281 | 4 doc files and no docs site |
| `com.google.j2objc:j2objc-annotations` | maven | 285 | licence NOASSERTION is not one context9 indexes |
| `io.vertx:vertx-core` | maven | 299 | licence NOASSERTION is not one context9 indexes |
| `io.springfox:springfox-swagger2` | maven | 306 | 5 doc files and no docs site |
| `org.xerial.snappy:snappy-java` | maven | 308 | 4 doc files and no docs site |
| `org.jacoco:org.jacoco.agent` | maven | 314 | licence NOASSERTION is not one context9 indexes |
| `org.typelevel:cats-core_2.13` | maven | 315 | licence NOASSERTION is not one context9 indexes |
| `javax.el:javax.el-api` | maven | 328 | archived or private |
| `javax.persistence:javax.persistence-api` | maven | 332 | archived or private |
| `com.squareup:javapoet` | maven | 339 | archived or private |
| `com.mysql:mysql-connector-j` | maven | 342 | licence NOASSERTION is not one context9 indexes |
| `org.scala-native:scala3lib_native0.5_3` | maven | 352 | licence NOASSERTION is not one context9 indexes |
| `org.elasticsearch:elasticsearch` | maven | 361 | licence NOASSERTION is not one context9 indexes |
| `com.github.tomakehurst:wiremock` | maven | 376 | 4 doc files and no docs site |
| `org.immutables:value` | maven | 387 | 1 doc files and no docs site |
| `org.reactivestreams:reactive-streams` | maven | 394 | licence MIT-0 is not one context9 indexes |
| `org.mapstruct:mapstruct` | maven | 425 | licence NOASSERTION is not one context9 indexes |
| `com.sun.mail:javax.mail` | maven | 429 | archived or private |
| `io.jsonwebtoken:jjwt-impl` | maven | 485 | 3 doc files and no docs site |
| `com.google.dagger:dagger` | maven | 493 | a fork |
| `jline:jline` | maven | 503 | licence NOASSERTION is not one context9 indexes |
| `io.github.classgraph:classgraph` | maven | 504 | 0 doc files and no docs site |
| `org.glassfish:javax.json` | maven | 511 | archived or private |
| `org.springframework.retry:spring-retry` | maven | 516 | archived or private |
| `org.liquibase:liquibase-core` | maven | 517 | licence NOASSERTION is not one context9 indexes |
| `com.typesafe.akka:akka-testkit_2.11` | maven | 523 | licence NOASSERTION is not one context9 indexes |
| `net.logstash.logback:logstash-logback-encoder` | maven | 526 | 5 doc files and no docs site |
| `com.esotericsoftware:kryo` | maven | 531 | 2 doc files and no docs site |
| `com.auth0:java-jwt` | maven | 535 | 2 doc files and no docs site |
| `org.eclipse.collections:eclipse-collections-api` | maven | 538 | licence none is not one context9 indexes |
| `com.google.zxing:core` | maven | 541 | 3 doc files and no docs site |
| `com.rabbitmq:amqp-client` | maven | 546 | licence NOASSERTION is not one context9 indexes |
| `org.codehaus.janino:janino` | maven | 571 | archived or private |
| `it.unimi.dsi:fastutil` | maven | 590 | 2 doc files and no docs site |
| `javax.servlet.jsp:javax.servlet.jsp-api` | maven | 593 | archived or private |
| `org.hibernate.javax.persistence:hibernate-jpa-2.1-api` | maven | 609 | archived or private |
| `com.ibm.icu:icu4j` | maven | 618 | licence NOASSERTION is not one context9 indexes |
| `com.github.bumptech.glide:glide` | maven | 620 | licence NOASSERTION is not one context9 indexes |
| `io.projectreactor.tools:blockhound` | maven | 627 | 6 doc files and no docs site |
| `javax.xml.ws:jaxws-api` | maven | 672 | archived or private |
| `com.aliyun:aliyun-java-sdk-core` | maven | 809 | licence NOASSERTION is not one context9 indexes |
| `org.codehaus.plexus:plexus-container-default` | maven | 820 | archived or private |
| `com.github.luben:zstd-jni` | maven | 824 | 0 doc files and no docs site |
| `io.github.openfeign:feign-core` | maven | 828 | 5 doc files and no docs site |
| `golang.org/x/sys` | go | 1 | no GitHub repository in its metadata |
| `golang.org/x/net` | go | 2 | no GitHub repository in its metadata |
| `golang.org/x/text` | go | 3 | no GitHub repository in its metadata |
| `golang.org/x/crypto` | go | 5 | no GitHub repository in its metadata |
| `gopkg.in/yaml.v3` | go | 6 | archived or private |
| `github.com/davecgh/go-spew` | go | 8 | 0 doc files and no docs site |
| `github.com/google/uuid` | go | 9 | 1 doc files and no docs site |
| `github.com/pkg/errors` | go | 12 | 0 doc files and no docs site |
| `golang.org/x/sync` | go | 13 | no GitHub repository in its metadata |
| `github.com/golang/protobuf` | go | 14 | 1 doc files and no docs site |
| `github.com/spf13/pflag` | go | 16 | a fork |
| `golang.org/x/tools` | go | 18 | no GitHub repository in its metadata |
| `github.com/google/go-cmp` | go | 20 | 1 doc files and no docs site |
| `github.com/cespare/xxhash/v2` | go | 22 | 0 doc files and no docs site |
| `github.com/json-iterator/go` | go | 23 | archived or private |
| `github.com/sirupsen/logrus` | go | 24 | 0 doc files and no docs site |
| `github.com/fsnotify/fsnotify` | go | 25 | 1 doc files and no docs site |
| `golang.org/x/exp` | go | 29 | no GitHub repository in its metadata |
| `golang.org/x/time` | go | 30 | no GitHub repository in its metadata |
| `golang.org/x/oauth2` | go | 31 | no GitHub repository in its metadata |
| `github.com/klauspost/compress` | go | 32 | licence NOASSERTION is not one context9 indexes |
| `golang.org/x/mod` | go | 34 | no GitHub repository in its metadata |
| `github.com/go-logr/logr` | go | 37 | 2 doc files and no docs site |
| `github.com/gogo/protobuf` | go | 39 | archived or private |
| `golang.org/x/term` | go | 40 | no GitHub repository in its metadata |
| `github.com/mitchellh/mapstructure` | go | 46 | archived or private |
| `github.com/pelletier/go-toml/v2` | go | 48 | licence NOASSERTION is not one context9 indexes |
| `github.com/spf13/cast` | go | 49 | 0 doc files and no docs site |
| `github.com/beorn7/perks` | go | 54 | a fork |
| `github.com/golang/groupcache` | go | 56 | 0 doc files and no docs site |
| `gopkg.in/ini.v1` | go | 57 | 1 doc files and no docs site |
| `github.com/golang/snappy` | go | 60 | 0 doc files and no docs site |
| `github.com/kr/pretty` | go | 62 | 0 doc files and no docs site |
| `github.com/mailru/easyjson` | go | 68 | 0 doc files and no docs site |
| `sigs.k8s.io/yaml` | go | 74 | a fork |
| `github.com/lib/pq` | go | 75 | licence NOASSERTION is not one context9 indexes |
| `github.com/klauspost/cpuid/v2` | go | 76 | 0 doc files and no docs site |
| `github.com/dustin/go-humanize` | go | 77 | licence NOASSERTION is not one context9 indexes |
| `github.com/go-playground/validator/v10` | go | 78 | 2 doc files and no docs site |
| `github.com/Microsoft/go-winio` | go | 82 | 1 doc files and no docs site |
| `github.com/BurntSushi/toml` | go | 84 | 3 doc files and no docs site |
| `github.com/mitchellh/go-homedir` | go | 85 | archived or private |
| `github.com/imdario/mergo` | go | 87 | 8 doc files and no docs site |
| `k8s.io/client-go` | go | 89 | 4 doc files and no docs site |
| `github.com/ugorji/go/codec` | go | 90 | 2 doc files and no docs site |
| `go.opencensus.io` | go | 95 | archived or private |
| `github.com/rogpeppe/go-internal` | go | 96 | 0 doc files and no docs site |
| `github.com/gin-contrib/sse` | go | 100 | a fork |
| `github.com/felixge/httpsnoop` | go | 103 | 0 doc files and no docs site |
| `github.com/hashicorp/golang-lru` | go | 106 | 1 doc files and no docs site |
| `github.com/google/gofuzz` | go | 108 | archived or private |
| `github.com/aws/aws-sdk-go` | go | 111 | archived or private |
| `go.opentelemetry.io/auto/sdk` | go | 112 | archived or private |
| `github.com/go-ole/go-ole` | go | 113 | 1 doc files and no docs site |
| `github.com/hashicorp/go-multierror` | go | 114 | 0 doc files and no docs site |
| `github.com/golang/mock` | go | 117 | archived or private |
| `github.com/cenkalti/backoff/v4` | go | 126 | 0 doc files and no docs site |
| `github.com/google/btree` | go | 127 | archived or private |
| `k8s.io/klog/v2` | go | 128 | a fork |
| `github.com/google/pprof` | go | 129 | 1 doc files and no docs site |
| `github.com/joho/godotenv` | go | 130 | 0 doc files and no docs site |
| `github.com/lucasb-eyer/go-colorful` | go | 139 | 0 doc files and no docs site |
| `github.com/russross/blackfriday/v2` | go | 144 | licence NOASSERTION is not one context9 indexes |
| `github.com/olekukonko/tablewriter` | go | 146 | 2 doc files and no docs site |
| `github.com/bytedance/sonic` | go | 147 | 6 doc files and no docs site |
| `github.com/opentracing/opentracing-go` | go | 149 | archived or private |
| `github.com/golang/glog` | go | 153 | 0 doc files and no docs site |
| `github.com/jinzhu/now` | go | 156 | 0 doc files and no docs site |
| `github.com/rs/zerolog` | go | 160 | 1 doc files and no docs site |
| `github.com/grpc-ecosystem/go-grpc-middleware` | go | 163 | 1 doc files and no docs site |
| `github.com/ghodss/yaml` | go | 166 | licence NOASSERTION is not one context9 indexes |
| `github.com/dgrijalva/jwt-go` | go | 167 | archived or private |
| `github.com/hashicorp/go-retryablehttp` | go | 171 | 0 doc files and no docs site |
| `github.com/mitchellh/copystructure` | go | 173 | archived or private |
| `github.com/valyala/bytebufferpool` | go | 175 | 0 doc files and no docs site |
| `github.com/go-viper/mapstructure/v2` | go | 176 | a fork |
| `github.com/shopspring/decimal` | go | 178 | licence NOASSERTION is not one context9 indexes |
| `github.com/emirpasic/gods` | go | 180 | licence NOASSERTION is not one context9 indexes |
| `github.com/evanphx/json-patch` | go | 184 | 0 doc files and no docs site |
| `github.com/Masterminds/semver/v3` | go | 185 | 1 doc files and no docs site |
| `github.com/hashicorp/go-immutable-radix` | go | 187 | 0 doc files and no docs site |
| `github.com/mitchellh/reflectwalk` | go | 188 | archived or private |
| `github.com/emicklei/go-restful/v3` | go | 193 | 1 doc files and no docs site |
| `github.com/xo/terminfo` | go | 195 | a fork |
| `github.com/muesli/termenv` | go | 203 | 1 doc files and no docs site |
| `github.com/shirou/gopsutil` | go | 205 | licence NOASSERTION is not one context9 indexes |
| `github.com/armon/go-metrics` | go | 209 | 1 doc files and no docs site |
| `gopkg.in/natefinch/lumberjack.v2` | go | 213 | 0 doc files and no docs site |
| `github.com/fxamacker/cbor/v2` | go | 231 | 3 doc files and no docs site |
| `github.com/charmbracelet/lipgloss` | go | 236 | 1 doc files and no docs site |
| `github.com/tidwall/gjson` | go | 238 | 1 doc files and no docs site |
| `github.com/hashicorp/go-plugin` | go | 240 | 4 doc files and no docs site |
| `github.com/StackExchange/wmi` | go | 244 | archived or private |
| `github.com/Azure/go-autorest` | go | 247 | archived or private |
| `github.com/spaolacci/murmur3` | go | 250 | 0 doc files and no docs site |
| `github.com/yusufpapurcu/wmi` | go | 251 | a fork |
| `github.com/rs/cors` | go | 254 | 0 doc files and no docs site |
| `github.com/go-errors/errors` | go | 255 | 0 doc files and no docs site |
| `github.com/cloudflare/circl` | go | 256 | licence NOASSERTION is not one context9 indexes |
| `github.com/grpc-ecosystem/go-grpc-prometheus` | go | 261 | archived or private |
| `github.com/konsorten/go-windows-terminal-sequences` | go | 265 | a fork |
| `github.com/gopherjs/gopherjs` | go | 269 | 4 doc files and no docs site |
| `github.com/syndtr/goleveldb` | go | 275 | 0 doc files and no docs site |
| `github.com/dlclark/regexp2` | go | 277 | 0 doc files and no docs site |
| `github.com/huandu/xstrings` | go | 280 | 1 doc files and no docs site |
| `github.com/gobwas/glob` | go | 285 | 0 doc files and no docs site |
| `github.com/charmbracelet/bubbletea` | go | 292 | 1 doc files and no docs site |
| `github.com/gomodule/redigo` | go | 295 | 0 doc files and no docs site |
| `github.com/sagikazarmark/slog-shim` | go | 298 | archived or private |
| `github.com/coreos/go-systemd` | go | 299 | 2 doc files and no docs site |
| `github.com/gogo/googleapis` | go | 312 | archived or private |
| `github.com/valyala/fasthttp` | go | 313 | 1 doc files and no docs site |
| `github.com/mitchellh/go-testing-interface` | go | 316 | archived or private |
| `github.com/hashicorp/consul/api` | go | 317 | licence NOASSERTION is not one context9 indexes |
| `github.com/atotto/clipboard` | go | 320 | 0 doc files and no docs site |
| `github.com/rcrowley/go-metrics` | go | 321 | archived or private |
| `github.com/godbus/dbus/v5` | go | 325 | 2 doc files and no docs site |
| `github.com/soheilhy/cmux` | go | 329 | 0 doc files and no docs site |
| `github.com/kisielk/errcheck` | go | 332 | 0 doc files and no docs site |
| `github.com/hashicorp/vault/api` | go | 337 | licence NOASSERTION is not one context9 indexes |
| `github.com/envoyproxy/go-control-plane` | go | 341 | 4 doc files and no docs site |
| `github.com/PuerkitoBio/urlesc` | go | 345 | archived or private |
| `github.com/Shopify/sarama` | go | 347 | 3 doc files and no docs site |
| `github.com/ebitengine/purego` | go | 350 | 0 doc files and no docs site |
| `go.uber.org/mock` | go | 352 | 1 doc files and no docs site |
| `github.com/gofrs/uuid` | go | 353 | 1 doc files and no docs site |
| `github.com/denisenkom/go-mssqldb` | go | 359 | 5 doc files and no docs site |
| `github.com/charmbracelet/bubbles` | go | 363 | 1 doc files and no docs site |
| `github.com/robfig/cron/v3` | go | 365 | 0 doc files and no docs site |
| `github.com/hashicorp/yamux` | go | 366 | 2 doc files and no docs site |
| `github.com/yuin/goldmark` | go | 368 | 4 doc files and no docs site |
| `github.com/bitly/go-simplejson` | go | 372 | 0 doc files and no docs site |
| `github.com/streadway/amqp` | go | 373 | 1 doc files and no docs site |
| `github.com/google/gnostic` | go | 377 | 5 doc files and no docs site |
| `github.com/dgraph-io/ristretto` | go | 378 | 3 doc files and no docs site |
| `github.com/mitchellh/hashstructure` | go | 383 | archived or private |
| `github.com/gophercloud/gophercloud` | go | 384 | licence NOASSERTION is not one context9 indexes |
| `github.com/smartystreets/goconvey` | go | 385 | licence NOASSERTION is not one context9 indexes |
| `github.com/oklog/run` | go | 387 | 0 doc files and no docs site |
| `github.com/google/shlex` | go | 391 | archived or private |
| `github.com/satori/go.uuid` | go | 395 | 0 doc files and no docs site |
| `github.com/prometheus/tsdb` | go | 398 | archived or private |
| `github.com/boombuler/barcode` | go | 400 | 0 doc files and no docs site |
| `github.com/hashicorp/go-msgpack` | go | 403 | a fork |
| `github.com/go-git/gcfg` | go | 404 | a fork |
| `github.com/elazarl/goproxy` | go | 410 | 0 doc files and no docs site |
| `sigs.k8s.io/randfill` | go | 415 | a fork |
| `github.com/pquerna/otp` | go | 417 | 0 doc files and no docs site |
| `gopkg.in/mgo.v2` | go | 418 | licence NOASSERTION is not one context9 indexes |
| `github.com/aliyun/alibaba-cloud-sdk-go` | go | 420 | archived or private |
| `github.com/blang/semver/v4` | go | 421 | 0 doc files and no docs site |
| `gopkg.in/src-d/go-git.v4` | go | 427 | archived or private |
| `github.com/go-task/slim-sprig` | go | 436 | a fork |
| `github.com/PuerkitoBio/goquery` | go | 437 | 1 doc files and no docs site |
| `github.com/envoyproxy/protoc-gen-validate` | go | 439 | archived or private |
| `go.uber.org/goleak` | go | 442 | 0 doc files and no docs site |
| `github.com/bradfitz/gomemcache` | go | 445 | 0 doc files and no docs site |
| `github.com/bwmarrin/discordgo` | go | 447 | 3 doc files and no docs site |
| `gopkg.in/square/go-jose.v2` | go | 449 | archived or private |
| `github.com/xeipuuv/gojsonschema` | go | 453 | licence none is not one context9 indexes |
| `github.com/jarcoal/httpmock` | go | 456 | 0 doc files and no docs site |
| `github.com/kr/pty` | go | 457 | archived or private |
| `github.com/rs/xid` | go | 459 | 0 doc files and no docs site |
| `gomodules.xyz/jsonpatch/v2` | go | 461 | a fork |
| `github.com/hashicorp/memberlist` | go | 462 | 3 doc files and no docs site |
| `github.com/coreos/go-oidc` | go | 464 | 3 doc files and no docs site |
| `go.uber.org/automaxprocs` | go | 468 | 2 doc files and no docs site |
| `contrib.go.opencensus.io/exporter/ocagent` | go | 473 | archived or private |
| `github.com/iancoleman/strcase` | go | 477 | 0 doc files and no docs site |
| `github.com/garyburd/redigo` | go | 478 | archived or private |
| `github.com/jackc/pgconn` | go | 480 | archived or private |
| `github.com/mitchellh/pointerstructure` | go | 481 | archived or private |
| `github.com/jackc/pgproto3/v2` | go | 487 | archived or private |
| `github.com/hashicorp/raft` | go | 491 | 4 doc files and no docs site |
| `github.com/digitalocean/godo` | go | 493 | licence NOASSERTION is not one context9 indexes |
| `github.com/vmware/govmomi` | go | 496 | 3 doc files and no docs site |
| `github.com/gliderlabs/ssh` | go | 497 | 0 doc files and no docs site |
| `github.com/dnaeon/go-vcr` | go | 500 | 0 doc files and no docs site |
| `contrib.go.opencensus.io/exporter/stackdriver` | go | 501 | archived or private |
| `github.com/chzyer/readline` | go | 502 | 1 doc files and no docs site |
| `github.com/samuel/go-zookeeper` | go | 503 | archived or private |
| `github.com/ory/dockertest` | go | 504 | 5 doc files and no docs site |
| `github.com/jackc/pgtype` | go | 507 | archived or private |
| `github.com/fsouza/go-dockerclient` | go | 517 | 0 doc files and no docs site |
| `github.com/keybase/go-crypto` | go | 530 | a fork |
| `github.com/gammazero/workerpool` | go | 532 | 1 doc files and no docs site |
| `github.com/tinylib/msgp` | go | 533 | 0 doc files and no docs site |
| `github.com/hashicorp/nomad/api` | go | 534 | licence NOASSERTION is not one context9 indexes |
| `github.com/mitchellh/gox` | go | 535 | archived or private |
| `github.com/Jeffail/gabs` | go | 536 | 1 doc files and no docs site |
| `github.com/minio/sha256-simd` | go | 538 | 0 doc files and no docs site |
| `github.com/nats-io/nats-streaming-server` | go | 541 | archived or private |
| `github.com/nlopes/slack` | go | 549 | archived or private |
| `github.com/hashicorp/mdns` | go | 550 | 1 doc files and no docs site |
| `github.com/go-ldap/ldap` | go | 554 | licence NOASSERTION is not one context9 indexes |
| `github.com/denverdino/aliyungo` | go | 560 | archived or private |
| `github.com/shirou/w32` | go | 561 | a fork |
| `github.com/mholt/certmagic` | go | 565 | 0 doc files and no docs site |
| `nhooyr.io/websocket` | go | 570 | a fork |
| `github.com/santhosh-tekuri/jsonschema/v6` | go | 577 | 0 doc files and no docs site |
| `github.com/gorhill/cronexpr` | go | 579 | archived or private |
| `github.com/microcosm-cc/bluemonday` | go | 580 | 3 doc files and no docs site |
| `github.com/nats-io/go-nats` | go | 583 | archived or private |
| `github.com/go-stomp/stomp` | go | 592 | a fork |
| `github.com/docker/docker-credential-helpers` | go | 603 | 0 doc files and no docs site |
| `github.com/joncalhoun/qson` | go | 604 | archived or private |
| `github.com/hashicorp/vault-plugin-auth-centrify` | go | 607 | archived or private |
| `github.com/lusis/slack-test` | go | 609 | archived or private |
| `github.com/lusis/go-slackbot` | go | 610 | archived or private |
| `github.com/marten-seemann/qtls` | go | 616 | archived or private |
| `github.com/niemeyer/pretty` | go | 620 | a fork |
| `github.com/benbjohnson/clock` | go | 623 | archived or private |
| `gopkg.in/gorethink/gorethink.v4` | go | 625 | 2 doc files and no docs site |
| `github.com/tidwall/sjson` | go | 629 | 0 doc files and no docs site |
| `github.com/centrify/cloud-golang-sdk` | go | 639 | archived or private |
| `github.com/briankassouf/jose` | go | 640 | a fork |
| `github.com/ory-am/common` | go | 641 | archived or private |
| `github.com/gregjones/httpcache` | go | 647 | archived or private |
| `github.com/uber/jaeger-client-go` | go | 657 | archived or private |
| `github.com/planetscale/vtprotobuf` | go | 661 | 1 doc files and no docs site |
| `github.com/manifoldco/promptui` | go | 662 | 1 doc files and no docs site |
| `github.com/swaggo/swag` | go | 663 | 3 doc files and no docs site |
| `github.com/oklog/ulid` | go | 666 | 2 doc files and no docs site |
| `github.com/peterbourgon/diskv` | go | 680 | 0 doc files and no docs site |
| `github.com/uber/jaeger-lib` | go | 683 | archived or private |
| `github.com/cockroachdb/errors` | go | 684 | 0 doc files and no docs site |
| `github.com/fatih/structs` | go | 690 | archived or private |
| `bundler` | rubygems | 1 | licence NOASSERTION is not one context9 indexes |
| `pry` | rubygems | 7 | licence NOASSERTION is not one context9 indexes |
| `i18n` | rubygems | 8 | 0 doc files and no docs site |
| `minitest` | rubygems | 11 | licence none is not one context9 indexes |
| `concurrent-ruby` | rubygems | 16 | licence NOASSERTION is not one context9 indexes |
| `rack` | rubygems | 20 | licence NOASSERTION is not one context9 indexes |
| `webmock` | rubygems | 22 | 0 doc files and no docs site |
| `addressable` | rubygems | 24 | 4 doc files and no docs site |
| `thor` | rubygems | 41 | 1 doc files and no docs site |
| `ffi` | rubygems | 47 | 0 doc files and no docs site |
| `builder` | rubygems | 54 | a fork |
| `parser` | rubygems | 64 | licence NOASSERTION is not one context9 indexes |
| `parallel` | rubygems | 70 | 0 doc files and no docs site |
| `rubyzip` | rubygems | 82 | 3 doc files and no docs site |
| `mail` | rubygems | 93 | 1 doc files and no docs site |
| `ruby-progressbar` | rubygems | 98 | 1 doc files and no docs site |
| `connection_pool` | rubygems | 102 | 0 doc files and no docs site |
| `loofah` | rubygems | 104 | 2 doc files and no docs site |
| `zeitwerk` | rubygems | 110 | 2 doc files and no docs site |
| `excon` | rubygems | 118 | 5 doc files and no docs site |
| `globalid` | rubygems | 128 | 1 doc files and no docs site |
| `thread_safe` | rubygems | 153 | archived or private |
| `redis` | rubygems | 157 | 8 doc files and no docs site |
| `dotenv` | rubygems | 161 | 0 doc files and no docs site |
| `netrc` | rubygems | 169 | a fork |
| `hashie` | rubygems | 194 | 4 doc files and no docs site |
| `simplecov-html` | rubygems | 196 | archived or private |
| `httparty` | rubygems | 202 | 3 doc files and no docs site |
| `byebug` | rubygems | 208 | 4 doc files and no docs site |
| `rest-client` | rubygems | 210 | 0 doc files and no docs site |
| `google-protobuf` | rubygems | 218 | licence NOASSERTION is not one context9 indexes |
| `terminal-table` | rubygems | 225 | 0 doc files and no docs site |
| `bcrypt` | rubygems | 229 | licence NOASSERTION is not one context9 indexes |
| `listen` | rubygems | 243 | 1 doc files and no docs site |
| `mini_magick` | rubygems | 257 | 0 doc files and no docs site |
| `bootsnap` | rubygems | 259 | 2 doc files and no docs site |
| `representable` | rubygems | 263 | a fork |
| `request_store` | rubygems | 279 | 0 doc files and no docs site |
| `sass` | rubygems | 283 | archived or private |
| `highline` | rubygems | 297 | licence NOASSERTION is not one context9 indexes |
| `sidekiq` | rubygems | 305 | licence NOASSERTION is not one context9 indexes |
| `responders` | rubygems | 309 | 0 doc files and no docs site |
| `rouge` | rubygems | 315 | licence NOASSERTION is not one context9 indexes |
| `eventmachine` | rubygems | 323 | licence NOASSERTION is not one context9 indexes |
| `arel` | rubygems | 327 | a fork |
| `jbuilder` | rubygems | 329 | 1 doc files and no docs site |
| `warden` | rubygems | 345 | 0 doc files and no docs site |
| `factory_bot_rails` | rubygems | 351 | 5 doc files and no docs site |
| `devise` | rubygems | 357 | 3 doc files and no docs site |
| `typhoeus` | rubygems | 365 | 2 doc files and no docs site |
| `pry-byebug` | rubygems | 377 | 2 doc files and no docs site |
| `awesome_print` | rubygems | 379 | 1 doc files and no docs site |
| `rack-cors` | rubygems | 385 | 0 doc files and no docs site |
| `oauth2` | rubygems | 389 | licence NOASSERTION is not one context9 indexes |
| `kaminari` | rubygems | 403 | 1 doc files and no docs site |
| `timecop` | rubygems | 407 | 0 doc files and no docs site |
| `spring` | rubygems | 423 | 1 doc files and no docs site |
| `kramdown` | rubygems | 427 | licence NOASSERTION is not one context9 indexes |
| `colored2` | rubygems | 432 | a fork |
| `brakeman` | rubygems | 434 | licence NOASSERTION is not one context9 indexes |
| `htmlentities` | rubygems | 442 | archived or private |
| `mysql2` | rubygems | 446 | 1 doc files and no docs site |
| `coffee-rails` | rubygems | 469 | a fork |
| `omniauth` | rubygems | 471 | 1 doc files and no docs site |
| `pry-rails` | rubygems | 473 | 0 doc files and no docs site |
| `xcodeproj` | rubygems | 479 | 0 doc files and no docs site |
| `fastimage` | rubygems | 491 | 0 doc files and no docs site |
| `database_cleaner` | rubygems | 495 | 2 doc files and no docs site |
| `http` | rubygems | 499 | 3 doc files and no docs site |
| `sassc` | rubygems | 509 | archived or private |
| `chunky_png` | rubygems | 511 | 4 doc files and no docs site |
| `thin` | rubygems | 547 | archived or private |
| `json-schema` | rubygems | 549 | 2 doc files and no docs site |
| `web-console` | rubygems | 564 | a fork |
| `nap` | rubygems | 568 | archived or private |
| `bullet` | rubygems | 576 | 1 doc files and no docs site |
| `http_parser.rb` | rubygems | 600 | a fork |
| `jeweler` | rubygems | 605 | 0 doc files and no docs site |
| `sass-listen` | rubygems | 606 | archived or private |
| `sassc-rails` | rubygems | 607 | archived or private |
| `guard-rspec` | rubygems | 610 | 1 doc files and no docs site |
| `parallel_tests` | rubygems | 621 | 0 doc files and no docs site |
| `activerecord-import` | rubygems | 629 | 1 doc files and no docs site |
| `vcr` | rubygems | 635 | licence NOASSERTION is not one context9 indexes |
| `colorize` | rubygems | 643 | 0 doc files and no docs site |
| `autoprefixer-rails` | rubygems | 655 | 0 doc files and no docs site |
| `celluloid` | rubygems | 659 | 4 doc files and no docs site |
| `stackprof` | rubygems | 665 | 0 doc files and no docs site |
| `rack-attack` | rubygems | 673 | 5 doc files and no docs site |
| `bundler-audit` | rubygems | 681 | 1 doc files and no docs site |
| `slop` | rubygems | 683 | 0 doc files and no docs site |
| `paper_trail` | rubygems | 695 | 3 doc files and no docs site |
| `xcpretty` | rubygems | 699 | licence NOASSERTION is not one context9 indexes |
| `browser` | rubygems | 701 | 0 doc files and no docs site |
| `rails-i18n` | rubygems | 707 | 0 doc files and no docs site |
| `rotp` | rubygems | 711 | 0 doc files and no docs site |
| `carrierwave` | rubygems | 713 | licence none is not one context9 indexes |
| `rufus-scheduler` | rubygems | 725 | 1 doc files and no docs site |
| `terminal-notifier` | rubygems | 737 | licence NOASSERTION is not one context9 indexes |
| `cocoapods` | rubygems | 741 | licence NOASSERTION is not one context9 indexes |
| `turbolinks` | rubygems | 745 | archived or private |
| `slack-notifier` | rubygems | 747 | 1 doc files and no docs site |
| `mocha` | rubygems | 752 | licence NOASSERTION is not one context9 indexes |
| `sanitize` | rubygems | 761 | 2 doc files and no docs site |
| `active_model_serializers` | rubygems | 763 | 3 doc files and no docs site |
| `shoulda` | rubygems | 767 | 2 doc files and no docs site |
| `redcarpet` | rubygems | 769 | 1 doc files and no docs site |
| `twilio-ruby` | rubygems | 770 | 8 doc files and no docs site |
| `debug` | rubygems | 773 | 4 doc files and no docs site |
| `rqrcode` | rubygems | 781 | 1 doc files and no docs site |
| `foreman` | rubygems | 785 | 0 doc files and no docs site |
| `chronic` | rubygems | 791 | 0 doc files and no docs site |
| `countries` | rubygems | 797 | 2 doc files and no docs site |
| `xcpretty-travis-formatter` | rubygems | 803 | archived or private |
| `celluloid-io` | rubygems | 812 | archived or private |
| `virtus` | rubygems | 815 | 2 doc files and no docs site |
| `premailer` | rubygems | 816 | licence NOASSERTION is not one context9 indexes |
| `ruby-rc4` | rubygems | 818 | archived or private |
| `stripe` | rubygems | 827 | 2 doc files and no docs site |
| `omniauth-google-oauth2` | rubygems | 835 | licence none is not one context9 indexes |
| `rspec-retry` | rubygems | 843 | archived or private |
| `letter_opener` | rubygems | 851 | 0 doc files and no docs site |
| `debase-ruby_core_source` | rubygems | 869 | a fork |
| `roo` | rubygems | 891 | 0 doc files and no docs site |
| `pdf-reader` | rubygems | 893 | 0 doc files and no docs site |
| `rbs` | rubygems | 897 | licence NOASSERTION is not one context9 indexes |
| `wisper` | rubygems | 899 | licence none is not one context9 indexes |
| `pundit` | rubygems | 921 | 3 doc files and no docs site |
| `codeclimate-test-reporter` | rubygems | 926 | archived or private |
| `appraisal` | rubygems | 931 | 2 doc files and no docs site |
| `premailer-rails` | rubygems | 932 | 0 doc files and no docs site |
| `eye` | rubygems | 935 | 0 doc files and no docs site |
| `better_errors` | rubygems | 944 | 0 doc files and no docs site |
| `memory_profiler` | rubygems | 950 | 0 doc files and no docs site |
| `prawn` | rubygems | 951 | licence NOASSERTION is not one context9 indexes |
| `sentry-raven` | rubygems | 954 | archived or private |
| `aasm` | rubygems | 956 | 4 doc files and no docs site |
| `kostya-sigar` | rubygems | 957 | a fork |
| `fakeweb` | rubygems | 959 | 0 doc files and no docs site |
| `will_paginate` | rubygems | 961 | 1 doc files and no docs site |
| `yajl-ruby` | rubygems | 962 | 0 doc files and no docs site |
| `capybara-screenshot` | rubygems | 963 | 0 doc files and no docs site |
| `diffy` | rubygems | 967 | 0 doc files and no docs site |
| `sshkit` | rubygems | 984 | 5 doc files and no docs site |
| `standard` | rubygems | 985 | licence NOASSERTION is not one context9 indexes |
| `turbolinks-source` | rubygems | 991 | archived or private |
| `simple_form` | rubygems | 1000 | 2 doc files and no docs site |
| `sidekiq-cron` | rubygems | 1002 | 0 doc files and no docs site |
| `cocoapods-deintegrate` | rubygems | 1012 | 0 doc files and no docs site |
| `rails-deprecated_sanitizer` | rubygems | 1017 | a fork |
| `docker-api` | rubygems | 1022 | 1 doc files and no docs site |
| `debugger` | rubygems | 1028 | archived or private |
| `slack-ruby-client` | rubygems | 1041 | 5 doc files and no docs site |
| `webpacker` | rubygems | 1044 | 6 doc files and no docs site |
| `fakefs` | rubygems | 1045 | 0 doc files and no docs site |
| `codecov` | rubygems | 1053 | archived or private |
| `treetop` | rubygems | 1055 | a fork |
| `compass` | rubygems | 1064 | licence NOASSERTION is not one context9 indexes |
| `lita` | rubygems | 1070 | archived or private |
| `ruby-prof` | rubygems | 1071 | licence NOASSERTION is not one context9 indexes |
| `jquery-ui-rails` | rubygems | 1089 | licence NOASSERTION is not one context9 indexes |
| `recaptcha` | rubygems | 1099 | 0 doc files and no docs site |
| `annotate` | rubygems | 1119 | licence NOASSERTION is not one context9 indexes |
| `benchmark-ips` | rubygems | 1133 | 0 doc files and no docs site |
| `curb` | rubygems | 1134 | licence NOASSERTION is not one context9 indexes |
| `rugged` | rubygems | 1135 | 0 doc files and no docs site |
| `activeresource` | rubygems | 1137 | 1 doc files and no docs site |
| `strong_migrations` | rubygems | 1138 | 1 doc files and no docs site |
| `wicked_pdf` | rubygems | 1175 | 0 doc files and no docs site |
| `ruby-kafka` | rubygems | 1265 | 1 doc files and no docs site |
| `hike` | rubygems | 1277 | archived or private |
| `phonelib` | rubygems | 1281 | 0 doc files and no docs site |
| `paranoia` | rubygems | 1283 | licence NOASSERTION is not one context9 indexes |
| `whenever` | rubygems | 1321 | 1 doc files and no docs site |
| `icalendar` | rubygems | 1329 | licence NOASSERTION is not one context9 indexes |
| `attr_encrypted` | rubygems | 1337 | 0 doc files and no docs site |
| `paperclip` | rubygems | 1351 | archived or private |
| `sdoc` | rubygems | 1355 | a fork |
| `libv8` | rubygems | 1359 | archived or private |
| `poltergeist` | rubygems | 1364 | archived or private |
| `bunny` | rubygems | 1365 | licence NOASSERTION is not one context9 indexes |
| `dry-equalizer` | rubygems | 1383 | archived or private |
