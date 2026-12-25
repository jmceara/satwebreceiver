// SPDX-License-Identifier: GPL-3.0-or-later

import { Check, ArrowDownToLine, ImageOff, Moon, Satellite, Search, Sun, ZoomIn } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';

import type { ApiClient } from '../api/client';
import { isApiClientError } from '../api/errors';
import {
  PUBLIC_NOT_FOUND_CODE,
  isAnimation,
  publicDownloadUrl,
  publicPreviewUrl,
  publicThumbnailUrl,
  type PublicProduct,
  type PublicSearchCatalog,
  type PublicSearchNode,
  type PublicSearchRequest,
} from '../api/publicGallery';
import { useRequest } from '../api/useRequest';
import { currentTheme, setTheme, type Theme } from '../app/theme';
import { Button } from '../components/Button';
import { Icon } from '../components/Icon';
import { cx } from '../components/cx';
import { useI18n } from '../i18n/useI18n';
import { LANGUAGES, type Language } from '../i18n/language';
import { ago, autoPeriod, isFullDisk, lookOf, periodChoices, productName, regionName, selectorName, shortName, utcClock, utcDay } from './naming';
import { OrbitMark } from './OrbitMark';
import { ProductRamp } from './ProductRamp';
import { AnimationCard, PublicAnimations } from './PublicAnimations';
import { isSearching, NO_SEARCH, PublicSearch, type AppliedSearch } from './PublicSearch';
import { builderLimits, charCount, composeFilter, decodeFilter, encodeFilter, toApi, type Choices } from './searchTree';
import { PublicViewer } from './PublicViewer';

export type PublicGalleryClient = Pick<
  ApiClient,
  'getPublicGallery' | 'getPublicLatest' | 'getPublicProducts' | 'searchPublicGallery' | 'getPublicTilesManifest' | 'getPublicOverlay' | 'getPublicPixel' | 'getPublicValues'
>;

/** Images asked for at once; "Load more" asks for the next ones. */
export const PAGE_SIZE = 48;
/** How often the newest images are asked for again, in milliseconds. */
const REFRESH_MS = 5 * 60_000;
/** How often the ages are updated, in milliseconds. */
const TICK_MS = 60_000;
/** Times a rendition that is not ready yet is asked for, and the wait between tries. */
const IMAGE_ATTEMPTS = 5;
const IMAGE_RETRY_MS = 2_000;

/** The short names of the languages on the switch: not words, the same in every language. */
const LANGUAGE_CODES: Readonly<Record<Language, string>> = { en: 'EN', 'pt-BR': 'PT' };

interface PublicGalleryAppProps {
  readonly api: PublicGalleryClient;
  /** Replaces `fetch` for the viewer (tests). */
  readonly fetcher?: typeof fetch | undefined;
  /** Replaces the clock (tests). */
  readonly now?: (() => number) | undefined;
}

/**
 * A picture of the gallery that may not be made yet: a rendition answers `503` until the station makes it, so the
 * picture is asked for again a few times before a neutral placeholder is shown. Never an invented image.
 */
function RetryImage({ src, alt, className }: { readonly src: string; readonly alt: string; readonly className?: string }) {
  const [attempt, setAttempt] = useState(0);
  const [loaded, setLoaded] = useState(false);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => {
    window.clearTimeout(timer.current);
  }, []);
  if (attempt >= IMAGE_ATTEMPTS) {
    return (
      <span className={cx('pg-missing', className)} role="img" aria-label={alt}>
        <Icon icon={ImageOff} />
      </span>
    );
  }
  return (
    <img
      key={attempt}
      className={cx(className, loaded && 'is-loaded')}
      src={src}
      alt={alt}
      loading="lazy"
      decoding="async"
      onLoad={() => {
        setLoaded(true);
      }}
      onError={() => {
        timer.current = window.setTimeout(() => {
          setAttempt((n) => n + 1);
        }, IMAGE_RETRY_MS);
      }}
    />
  );
}

/** The page shown when the gallery is off or the station shares nothing: no hint of anything else. */
function Unavailable() {
  const { t } = useI18n();
  return (
    <main className="pg-unavailable" id="main-content">
      <Icon icon={Satellite} />
      <h1>{t('publicGallery.unavailableTitle')}</h1>
      <p>{t('publicGallery.unavailableText')}</p>
    </main>
  );
}

function TopBar({ title, updated }: { readonly title: string; readonly updated: string | null }) {
  const { t, language, setLanguage } = useI18n();
  const [theme, setThemeState] = useState<Theme>(currentTheme);
  const nextTheme: Theme = theme === 'dark' ? 'light' : 'dark';
  const themeLabel = t(nextTheme === 'dark' ? 'publicGallery.switchToDark' : 'publicGallery.switchToLight');
  return (
    <header className="pg-topbar">
      <div className="pg-wrap pg-topbar-in">
        <div className="pg-brand">
          <span className="pg-brand-mark">
            <OrbitMark satellite />
          </span>
          <span className="pg-brand-text">
            <strong>{title}</strong>
            <small>{t('publicGallery.subtitle')}</small>
          </span>
        </div>
        <div className="pg-top-actions">
          {updated !== null && (
            <span className="pg-live">
              <i aria-hidden="true" />
              {t('publicGallery.updated', { ago: updated })}
            </span>
          )}
          <div className="pg-seg" role="group" aria-label={t('publicGallery.language')}>
            {LANGUAGES.map((code) => (
              <button
                key={code}
                type="button"
                lang={code}
                aria-pressed={language === code}
                onClick={() => {
                  setLanguage(code);
                }}
              >
                {LANGUAGE_CODES[code]}
              </button>
            ))}
          </div>
          <button
            type="button"
            className="pg-icon-button"
            aria-label={themeLabel}
            title={themeLabel}
            onClick={() => {
              setTheme(nextTheme);
              setThemeState(nextTheme);
            }}
          >
            <Icon icon={theme === 'dark' ? Sun : Moon} />
          </button>
        </div>
      </div>
    </header>
  );
}

interface Listing {
  /** The filters the listing answers: a listing of other filters is not shown. */
  readonly of: string | null;
  readonly items: readonly PublicProduct[];
  readonly total: number;
  readonly cursor: string | null;
  /** `limited`: the station refused the request because this visitor asked too often. */
  readonly status: 'loading' | 'ready' | 'error' | 'limited';
}

/** How a listing that was not answered is shown. */
function failed(cause: unknown): 'error' | 'limited' {
  return isApiClientError(cause) && cause.status === 429 ? 'limited' : 'error';
}

/** The list query of the filters: the period counts back from `now`. */
function listQuery(products: readonly string[], region: string, days: number, now: number) {
  return {
    products,
    regions: region === '' ? [] : [region],
    from: new Date(now - days * 86_400_000).toISOString(),
    limit: PAGE_SIZE,
  };
}

/** The search of the filters: the page's own conditions and the visitor's, all ANDed (task 393). */
function searchRequest(
  applied: AppliedSearch,
  catalog: PublicSearchCatalog,
  choices: Choices,
  products: readonly string[],
  region: string,
  days: number,
  now: number,
  page: number,
): PublicSearchRequest {
  const limits = builderLimits(catalog.limits);
  const extras: PublicSearchNode[] = [];
  const text = applied.text.trim();
  if (text !== '') extras.push({ field: 'title', operator: 'contains', value: text });
  if (products.length === 1) extras.push({ field: 'product', operator: 'eq', value: products[0] ?? '' });
  if (products.length > 1) {
    const chunks: PublicSearchNode[] = [];
    for (let at = 0; at < products.length; at += catalog.limits.maxInValues) {
      chunks.push({ field: 'product', operator: 'in', value: products.slice(at, at + catalog.limits.maxInValues) });
    }
    extras.push(chunks.length === 1 && chunks[0] !== undefined ? chunks[0] : { op: 'or', children: chunks });
  }
  if (region !== '') extras.push({ field: 'region', operator: 'eq', value: region });
  extras.push({ field: 'time', operator: 'between', value: [new Date(now - days * 86_400_000).toISOString(), null] });
  const filter = composeFilter(toApi(applied.tree, choices, limits), extras);
  return { filter, sort: 'newest', page, pageSize: catalog.limits.defaultPageSize };
}

/** What the address held when the page opened: the search to apply, and whether something in it was not valid. */
function readAddress(catalog: PublicSearchCatalog, choices: Choices): { readonly applied: AppliedSearch; readonly ignored: boolean } {
  const parameters = new URLSearchParams(window.location.search);
  const text = (parameters.get('q') ?? '').trim();
  const encoded = parameters.get('f');
  const tree = encoded === null ? null : decodeFilter(encoded, catalog, choices, builderLimits(catalog.limits));
  const textFits = text === '' || (charCount(text) >= catalog.limits.minContainsChars && text.length <= catalog.limits.maxValueBytes);
  return {
    applied: { text: textFits ? text : '', tree: tree ?? NO_SEARCH.tree },
    ignored: (encoded !== null && tree === null) || !textFits,
  };
}

/** The address parameters of the search: the text (`q`) and the filter (`f`). */
function writeAddress(applied: AppliedSearch, catalog: PublicSearchCatalog, choices: Choices) {
  const url = new URL(window.location.href);
  url.searchParams.delete('q');
  url.searchParams.delete('f');
  const text = applied.text.trim();
  if (text !== '') url.searchParams.set('q', text);
  const tree = toApi(applied.tree, choices, builderLimits(catalog.limits));
  if (tree !== null) url.searchParams.set('f', encodeFilter(tree));
  window.history.replaceState(window.history.state, '', url);
}

interface Ask {
  readonly applied: AppliedSearch;
  /** Set while a search is on; the plain list otherwise. */
  readonly catalog: PublicSearchCatalog | null;
  readonly choices: Choices;
  readonly chosen: readonly string[];
  readonly onlyImages: readonly string[];
  readonly region: string;
  readonly days: number;
  readonly now: number;
}

interface Answer {
  readonly items: readonly PublicProduct[];
  readonly total: number;
  readonly cursor: string | null;
}

/** One page of the grid: the search when there is one, the plain list otherwise. A cursor `pN` is a page of the search. */
async function fetchListing(api: PublicGalleryClient, ask: Ask, cursor: string | null, signal?: AbortSignal): Promise<Answer> {
  const options = signal === undefined ? undefined : { signal };
  if (ask.catalog !== null) {
    const page = cursor === null ? 1 : Number(cursor.slice(1));
    const found = await api.searchPublicGallery(
      searchRequest(ask.applied, ask.catalog, ask.choices, ask.chosen, ask.region, ask.days, ask.now, page),
      options,
    );
    return { items: found.items, total: found.total, cursor: found.nextPage === null ? null : `p${String(found.nextPage)}` };
  }
  const query = listQuery(ask.chosen.length > 0 ? ask.chosen : ask.onlyImages, ask.region, ask.days, ask.now);
  const found = await api.getPublicProducts(cursor === null ? query : { ...query, cursor }, options);
  return { items: found.items, total: found.total, cursor: found.nextCursor };
}

const EMPTY_LISTING: Listing = { of: null, items: [], total: 0, cursor: null, status: 'loading' };

/**
 * The public gallery page (task 274, ADR-036; reference mockup `docs/frontend/mockups/public-gallery.html`): the newest
 * image of the first published product, the newest of each product, and every published image of the window in a grid
 * grouped by day, with filters by product, period and region and a viewer with zoom and download. It is rendered
 * without a session, a WebSocket or the menu and links to no private page.
 */
export function PublicGalleryApp({ api, fetcher, now = Date.now }: PublicGalleryAppProps) {
  const { t, language } = useI18n();
  const loadGallery = useCallback((signal: AbortSignal) => api.getPublicGallery({ signal }), [api]);
  const loadLatest = useCallback((signal: AbortSignal) => api.getPublicLatest({ signal }), [api]);
  const gallery = useRequest(loadGallery);
  const latest = useRequest(loadLatest);
  const [clock, setClock] = useState(now);
  const [chosen, setChosen] = useState<readonly string[]>([]);
  // `null` until the visitor picks a period: the shortest one that holds the newest image.
  const [pickedDays, setDays] = useState<number | null>(null);
  const [region, setRegion] = useState('');
  // `null` until the visitor searches: then what the address held when the page opened is applied.
  const [picked, setApplied] = useState<AppliedSearch | null>(null);
  const [loaded, setListing] = useState<Listing>(EMPTY_LISTING);
  // Another try of the first page after it failed.
  const [attempt, setAttempt] = useState(0);
  const [viewer, setViewer] = useState<{ readonly items: readonly PublicProduct[]; readonly index: number } | null>(null);
  const opener = useRef<HTMLElement | null>(null);
  const { reload: reloadLatest } = latest;

  useEffect(() => {
    const tick = window.setInterval(() => {
      setClock(now());
    }, TICK_MS);
    const refresh = window.setInterval(reloadLatest, REFRESH_MS);
    return () => {
      window.clearInterval(tick);
      window.clearInterval(refresh);
    };
  }, [now, reloadLatest]);

  const description = gallery.data;
  // The animations are chosen on their own (task 392): the grid and the chips are the images'.
  const imageProducts = useMemo(() => (description?.products ?? []).filter((p) => p.kind !== 'animation'), [description]);
  const imageSelectors = useMemo(() => imageProducts.map((p) => p.selector), [imageProducts]);
  const animationSelectors = useMemo(
    () => (description?.products ?? []).filter((p) => p.kind === 'animation').map((p) => p.selector),
    [description],
  );
  const hasImages = imageSelectors.length > 0;
  const catalog = description?.search;
  const searchChoices = useMemo<Choices>(() => {
    const kinds = catalog?.fields.find((f) => f.field === 'kind')?.values ?? ['image', 'animation'];
    const selectors = (description?.products ?? []).map((p) => p.selector);
    return (field) => (field === 'kind' ? kinds : field === 'product' ? selectors : undefined);
  }, [catalog, description]);
  const fromAddress = useMemo(() => (catalog === undefined ? null : readAddress(catalog, searchChoices)), [catalog, searchChoices]);
  const applied = picked ?? fromAddress?.applied ?? NO_SEARCH;
  const addressNotice = picked === null && fromAddress?.ignored === true ? t('publicGallery.search.addressIgnored') : null;
  const searchActive = catalog !== undefined && hasImages && isSearching(applied);
  const searchKey = searchActive ? JSON.stringify([applied.text, applied.tree]) : '';
  // With animations published "all" must still mean the images, so they are named; otherwise the list takes none.
  const onlyImages = useMemo(() => (animationSelectors.length > 0 ? imageSelectors : []), [animationSelectors, imageSelectors]);
  const latestReady = latest.status !== 'loading';
  const newestTime = (latest.data?.items ?? []).filter((item) => !isAnimation(item)).reduce((best, item) => Math.max(best, Date.parse(item.time)), 0);
  const choices = periodChoices(description?.maxAgeDays ?? 1);
  const days = pickedDays ?? autoPeriod(choices, newestTime, clock);
  // The applied search is kept in the address so it can be shared.
  useEffect(() => {
    if (catalog === undefined) return;
    writeAddress(applied, catalog, searchChoices);
  }, [applied, catalog, searchChoices]);

  useEffect(() => {
    document.title = description?.title ?? t('publicGallery.defaultTitle');
  }, [description, t]);

  // The first page of the grid, again whenever a filter changes.
  const queryKey = JSON.stringify([chosen, region, days, searchKey]);
  useEffect(() => {
    if (description === null || !latestReady) return undefined;
    const controller = new AbortController();
    const key = JSON.stringify([chosen, region, days, searchKey]);
    const ask: Ask = { applied, catalog: searchActive ? catalog : null, choices: searchChoices, chosen, onlyImages, region, days, now: now() };
    fetchListing(api, ask, null, controller.signal).then(
      (page) => {
        setListing({ of: key, items: page.items, total: page.total, cursor: page.cursor, status: 'ready' });
      },
      (cause: unknown) => {
        if (!controller.signal.aborted) setListing({ ...EMPTY_LISTING, of: key, status: failed(cause) });
      },
    );
    return () => {
      controller.abort();
    };
  // `applied` is read through `searchKey`, which changes with it.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [api, chosen, onlyImages, region, days, now, description, latestReady, searchKey, searchActive, catalog, searchChoices, attempt]);

  const listing = loaded.of === queryKey ? loaded : EMPTY_LISTING;

  const loadMore = () => {
    const { cursor } = listing;
    if (cursor === null) return;
    setListing((current) => ({ ...current, status: 'loading' }));
    const ask: Ask = { applied, catalog: searchActive ? catalog : null, choices: searchChoices, chosen, onlyImages, region, days, now: now() };
    fetchListing(api, ask, cursor).then(
      (page) => {
        setListing((current) => ({
          of: current.of,
          items: [...current.items, ...page.items],
          total: page.total,
          cursor: page.cursor,
          status: 'ready',
        }));
      },
      (cause: unknown) => {
        setListing((current) => ({ ...current, status: failed(cause) }));
      },
    );
  };

  if (gallery.status === 'error') {
    if (isApiClientError(gallery.error) && gallery.error.code === PUBLIC_NOT_FOUND_CODE) return <Unavailable />;
    return (
      <main className="pg-unavailable" id="main-content">
        <h1>{t('publicGallery.loadFailed')}</h1>
        <Button onClick={gallery.reload}>{t('publicGallery.retry')}</Button>
      </main>
    );
  }
  if (description === null) return <main className="pg-loading" id="main-content" aria-busy="true" />;

  const latestItems = (latest.data?.items ?? []).filter((item) => !isAnimation(item));
  const title = description.title ?? t('publicGallery.defaultTitle');
  const newest = latestItems.reduce<string | null>((best, item) => (best === null || item.time > best ? item.time : best), null);
  const hero = latestItems.find((item) => item.rule !== null && isFullDisk(item.region)) ?? latestItems[0] ?? null;
  const regions = [...new Set([...latestItems, ...listing.items].map((item) => item.region).filter((r): r is string => r !== null))].sort();
  const name = (product: PublicProduct) => productName(product, description, t);
  const open = (items: readonly PublicProduct[], index: number, from: HTMLElement) => {
    opener.current = from;
    setViewer({ items, index });
  };
  const allChosen = chosen.length === 0;
  // A search also finds animations: they are cards that play in the page, not tiles for the viewer.
  const imageResults = listing.items.filter((item) => !isAnimation(item));
  const animationResults = listing.items.filter(isAnimation);
  const animations = (
    <PublicAnimations api={api} gallery={description} selectors={animationSelectors} name={name} now={clock} />
  );

  return (
    <div className="pg-page">
      <a className="pg-skip" href="#main-content">
        {t('layout.skipToContent')}
      </a>
      <TopBar title={title} updated={newest === null ? null : ago(newest, clock, t)} />
      <main id="main-content">
        {hero === null && <h1 className="pg-sr">{title}</h1>}
        {hero !== null && (
          <div className="pg-hero-shell">
            <section className="pg-wrap pg-hero" aria-labelledby="pg-hero-title">
              <div>
                <span className="pg-eyebrow">
                  <ProductRamp look={lookOf(hero.product)} />
                  {t('publicGallery.eyebrow', {
                    satellite: (hero.satellite ?? '').toUpperCase(),
                    region: hero.region === null ? '' : regionName(hero.region, t),
                  })}
                </span>
                <h1 id="pg-hero-title">{name(hero)}</h1>
                <p className="pg-hero-time">{utcClock(hero.time, language)}</p>
                <p className="pg-hero-sub">
                  {new Intl.DateTimeFormat(language, {
                    weekday: 'long',
                    day: 'numeric',
                    month: 'long',
                    year: 'numeric',
                    timeZone: 'UTC',
                  }).format(Date.parse(hero.time))}
                  {' · '}
                  {ago(hero.time, clock, t)}
                </p>
                <div className="pg-hero-actions">
                  <Button
                    variant="primary"
                    onClick={(event) => {
                      open([hero], 0, event.currentTarget);
                    }}
                  >
                    <Icon icon={ZoomIn} />
                    {t('publicGallery.openViewer')}
                  </Button>
                  <a className="button button-secondary" href={publicDownloadUrl(hero.id)} download>
                    <Icon icon={ArrowDownToLine} />
                    {t('publicGallery.download')}
                  </a>
                </div>
                <dl className="pg-hero-facts">
                  <div>
                    <dt>{t('publicGallery.satellite')}</dt>
                    <dd>{(hero.satellite ?? '').toUpperCase()}</dd>
                  </div>
                  {hero.widthPx !== null && hero.heightPx !== null && (
                    <div>
                      <dt>{t('publicGallery.size')}</dt>
                      <dd>{`${String(hero.widthPx)} × ${String(hero.heightPx)}`}</dd>
                    </div>
                  )}
                  {hero.channel !== null && hero.channel !== '' ? (
                    <div>
                      <dt>{t('publicGallery.channels')}</dt>
                      <dd>{hero.channel.split(/\s*[+,]\s*/).join(' + ')}</dd>
                    </div>
                  ) : (
                    hero.region !== null && (
                      <div>
                        <dt>{t('publicGallery.region')}</dt>
                        <dd>{regionName(hero.region, t)}</dd>
                      </div>
                    )
                  )}
                </dl>
              </div>
              <div className={cx('pg-hero-visual', isFullDisk(hero.region) && 'is-disk')}>
                <div className="pg-orbit" aria-hidden="true" />
                <button
                  type="button"
                  className="pg-hero-image"
                  aria-label={t('publicGallery.openImage', { product: name(hero), time: utcClock(hero.time, language) })}
                  onClick={(event) => {
                    open([hero], 0, event.currentTarget);
                  }}
                >
                  <RetryImage src={publicPreviewUrl(hero.id)} alt="" />
                  <span className="pg-hero-hint" aria-hidden="true">
                    <Icon icon={Search} />
                    {t('publicGallery.clickToZoom')}
                  </span>
                </button>
              </div>
            </section>
          </div>
        )}

        {latestItems.length > 0 && (
          <section className="pg-wrap pg-block" aria-labelledby="pg-latest-title">
            <SectionHead id="pg-latest-title" title={t('publicGallery.latestTitle')} text={t('publicGallery.latestText')} />
            <div className="pg-latest">
              {latestItems.map((item, index) => (
                <button
                  key={item.id}
                  type="button"
                  className="pg-card"
                  onClick={(event) => {
                    open(latestItems, index, event.currentTarget);
                  }}
                >
                  <span className="pg-sr">{`${t('publicGallery.openImage', { product: name(item), time: utcClock(item.time, language) })}. `}</span>
                  <span className={cx('pg-thumb', isFullDisk(item.region) && 'is-disk')}>
                    <RetryImage src={publicThumbnailUrl(item.id)} alt="" />
                  </span>
                  <span className="pg-card-body">
                    <span className="pg-card-name">
                      <ProductRamp look={lookOf(item.product)} />
                      <span>{name(item)}</span>
                    </span>
                    <span className="pg-card-row">
                      <span className="pg-mono">{utcClock(item.time, language)}</span>
                      <span className="pg-muted">{ago(item.time, clock, t)}</span>
                    </span>
                  </span>
                </button>
              ))}
            </div>
          </section>
        )}

        {animations}

        {hasImages && (
        <section className="pg-wrap pg-block" aria-labelledby="pg-all-title">
          <SectionHead
            id="pg-all-title"
            title={t('publicGallery.allTitle')}
            text={t('publicGallery.allText', { count: description.maxAgeDays })}
            aside={listing.status === 'ready' ? t('publicGallery.count', { count: listing.total }) : null}
          />
          {catalog !== undefined && (
            <PublicSearch
              catalog={catalog}
              products={description.products}
              applied={applied}
              notice={addressNotice}
              onApply={setApplied}
            />
          )}
          <div className={imageProducts.length > 8 ? 'pg-filters pg-filters-tall' : 'pg-filters'}>
            <div className="pg-chips" role="group" aria-label={t('publicGallery.productTypes')}>
              <Chip
                pressed={allChosen}
                onClick={() => {
                  setChosen([]);
                }}
              >
                {t('publicGallery.all')}
              </Chip>
              {imageProducts.map((selector) => (
                <Chip
                  key={selector.selector}
                  title={selectorName(selector, t)}
                  ramp={<ProductRamp look={lookOf(selector.selector)} />}
                  pressed={!allChosen && chosen.includes(selector.selector)}
                  onClick={() => {
                    setChosen((list) =>
                      list.includes(selector.selector) ? list.filter((s) => s !== selector.selector) : [...list, selector.selector],
                    );
                  }}
                >
                  {selectorName(selector, t)}
                </Chip>
              ))}
            </div>
            <div className="pg-filter-right">
              <div className="pg-seg" role="group" aria-label={t('publicGallery.period')}>
                {choices.map((choice) => (
                  <button
                    key={choice}
                    type="button"
                    aria-pressed={days === choice}
                    onClick={() => {
                      setDays(choice);
                    }}
                  >
                    {choice === 1 ? t('publicGallery.lastDay') : t('publicGallery.lastDays', { count: choice })}
                  </button>
                ))}
              </div>
              {regions.length > 1 && (
                <select
                  className="pg-select"
                  aria-label={t('publicGallery.regions')}
                  value={region}
                  onChange={(event) => {
                    setRegion(event.target.value);
                  }}
                >
                  <option value="">{t('publicGallery.allRegions')}</option>
                  {regions.map((value) => (
                    <option key={value} value={value}>
                      {regionName(value, t)}
                    </option>
                  ))}
                </select>
              )}
            </div>
          </div>
          {!(listing.status === 'ready' && imageResults.length === 0 && animationResults.length > 0) && (
          <Grid
            listing={{ ...listing, items: imageResults }}
            empty={latestItems.length === 0 && allChosen && !searchActive ? t('publicGallery.nothingYet') : t('publicGallery.noMatch')}
            onOpen={open}
            name={name}
            now={clock}
          />
          )}
          {animationResults.length > 0 && (
            <div className="pg-anims pg-anims-results">
              {animationResults.map((item) => (
                <AnimationCard key={item.id} item={item} label={name(item)} now={clock} />
              ))}
            </div>
          )}
          {listing.cursor !== null && (
            <div className="pg-more">
              <Button variant="secondary" disabled={listing.status === 'loading'} onClick={loadMore}>
                {t('publicGallery.loadMore')}
              </Button>
            </div>
          )}
          {(listing.status === 'error' || listing.status === 'limited') && (
            <div className="pg-more">
              <p className="pg-error" role="alert">
                {t(listing.status === 'limited' ? 'errors.api.rate_limited' : 'publicGallery.loadFailed')}
              </p>
              {listing.items.length === 0 && (
                <Button
                  onClick={() => {
                    setListing(EMPTY_LISTING);
                    setAttempt((n) => n + 1);
                  }}
                >
                  {t('publicGallery.retry')}
                </Button>
              )}
            </div>
          )}
        </section>
        )}
      </main>
      <footer className="pg-footer">
        <div className="pg-wrap pg-foot">
          <div>
            <p>{t('publicGallery.footReceived')}</p>
            <p>
              {description.station === null
                ? t('publicGallery.footLocationHidden')
                : t('publicGallery.footLocation', {
                    latitude: description.station.latitude.toFixed(1),
                    longitude: description.station.longitude.toFixed(1),
                  })}
            </p>
            {description.products.some((selector) => selector.selector === 'rule:fc') && <p>{t('publicGallery.footCredit')}</p>}
            <p>{t('publicGallery.footMap')}</p>
          </div>
          <div className="pg-foot-right">
            <p>{t('publicGallery.footTimes')}</p>
            <p className="pg-powered">
              <OrbitMark />
              {t('publicGallery.footPowered')}
            </p>
          </div>
        </div>
      </footer>
      {viewer !== null && (
        <PublicViewer
          api={api}
          fetcher={fetcher}
          items={viewer.items}
          index={viewer.index}
          name={name}
          onIndex={(index) => {
            setViewer((current) => (current === null ? null : { ...current, index }));
          }}
          onClose={() => {
            setViewer(null);
            opener.current?.focus({ preventScroll: true });
          }}
        />
      )}
    </div>
  );
}

function SectionHead({ id, title, text, aside = null }: { readonly id: string; readonly title: string; readonly text: string; readonly aside?: string | null }) {
  return (
    <div className="pg-section-head">
      <div>
        <h2 id={id}>{title}</h2>
        <p>{text}</p>
      </div>
      {aside !== null && (
        <span className="pg-count" aria-live="polite">
          {aside}
        </span>
      )}
    </div>
  );
}

function Chip({
  pressed,
  onClick,
  title,
  ramp,
  children,
}: {
  readonly pressed: boolean;
  readonly onClick: () => void;
  readonly title?: string;
  readonly ramp?: ReactNode;
  readonly children: ReactNode;
}) {
  return (
    <button type="button" className="pg-chip" aria-pressed={pressed} title={title} onClick={onClick}>
      {pressed && <Icon icon={Check} />}
      {ramp}
      <span className="pg-chip-text">{children}</span>
    </button>
  );
}

function Grid({
  listing,
  empty,
  onOpen,
  name,
  now,
}: {
  readonly now: number;
  readonly listing: Listing;
  readonly empty: string;
  readonly onOpen: (items: readonly PublicProduct[], index: number, from: HTMLElement) => void;
  readonly name: (product: PublicProduct) => string;
}) {
  const { t, language } = useI18n();
  if (listing.status === 'ready' && listing.items.length === 0) return <p className="pg-empty">{empty}</p>;
  const today = utcDay(new Date(now).toISOString());
  const yesterday = utcDay(new Date(now - 86_400_000).toISOString());
  const dayLabel = (day: string) =>
    day === today
      ? t('publicGallery.today')
      : day === yesterday
        ? t('publicGallery.yesterday')
        : new Intl.DateTimeFormat(language, { weekday: 'long', day: 'numeric', month: 'long', timeZone: 'UTC' }).format(
            Date.parse(`${day}T12:00:00Z`),
          );
  const cells: ReactNode[] = [];
  let lastDay: string | null = null;
  listing.items.forEach((item, index) => {
    const day = utcDay(item.time);
    if (day !== lastDay) {
      cells.push(
        <h3 key={`day-${day}`} className="pg-day">
          {dayLabel(day)}
        </h3>,
      );
      lastDay = day;
    }
    const clock = utcClock(item.time, language);
    cells.push(
      <button
        key={item.id}
        type="button"
        className="pg-tile"
        title={name(item)}
        onClick={(event) => {
          onOpen(listing.items, index, event.currentTarget);
        }}
      >
        <span className="pg-sr">{`${t('publicGallery.openImage', { product: name(item), time: clock })}. `}</span>
        <span className={cx('pg-thumb', isFullDisk(item.region) && 'is-disk')}>
          <RetryImage src={publicThumbnailUrl(item.id)} alt="" />
        </span>
        <span className="pg-badge">
          <ProductRamp look={lookOf(item.product)} className="pg-ramp-dot" />
          <span>{shortName(item, name(item))}</span>
        </span>
        <span className="pg-caption">
          <strong>{clock.replace(' UTC', '')}</strong>
          <span>{item.status === 'incomplete' ? t('publicGallery.incomplete') : item.region === null ? '' : regionName(item.region, t)}</span>
        </span>
      </button>,
    );
  });
  return (
    <div className="pg-grid" aria-busy={listing.status === 'loading'}>
      {cells}
    </div>
  );
}
