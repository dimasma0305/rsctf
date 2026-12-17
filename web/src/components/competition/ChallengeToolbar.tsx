import {
  Button,
  Group,
  NativeSelect,
  Popover,
  SegmentedControl,
  Select,
  Stack,
  Switch,
  Tabs,
  Text,
  VisuallyHidden,
} from '@mantine/core'
import { useMediaQuery } from '@mantine/hooks'
import {
  mdiEarth,
  mdiFileUploadOutline,
  mdiFilterVariant,
  mdiFormatListBulleted,
  mdiViewGridOutline,
} from '@mdi/js'
import { Icon } from '@mdi/react'
import { useEffect, useRef, useState, type RefObject } from 'react'
import { AccessibleModal } from '@Components/AccessibleModal'
import { SearchInput } from '@Components/ui/SearchInput'
import { useTranslation } from 'react-i18next'
import { useChallengeCategoryLabelMap } from '@Utils/Shared'
import type { ChallengeCategory } from '@Api'
import classes from '@Styles/ChallengePanel.module.css'
import type { ChallengeSort, ChallengeView } from './model'

type Kind = 'all' | 'jeopardy' | 'ad' | 'koth'

// Presentation only: the panel remains the single owner of filtering and reads.
export function ChallengeToolbar(props: {
  compact: boolean
  detailOverlayOpen: boolean
  search: string
  searchRef: RefObject<HTMLInputElement | null>
  onSearch: (value: string) => void
  view: ChallengeView
  onView: (value: ChallengeView) => void
  sort: ChallengeSort
  onSort: (value: ChallengeSort) => void
  category: ChallengeCategory | 'All'
  onCategory: (value: ChallengeCategory | 'All') => void
  categories: { value: ChallengeCategory; count: number }[]
  kind: Kind
  onKind: (value: Kind) => void
  kinds: Exclude<Kind, 'all'>[]
  hideSolved: boolean
  onHideSolved: (value: boolean) => void
  shown: number
  total: number
  onReset: () => void
  onResetList: () => void
  onWriteup?: () => void
}) {
  const { t } = useTranslation()
  const filterRef = useRef<HTMLButtonElement>(null)
  const controlsRef = useRef<HTMLDivElement>(null)
  const [filtersOpened, setFiltersOpened] = useState(false)
  // The replacement dialog never saw the original opener. Restore focus from
  // the stable toolbar, unless the player already moved to another control.
  const restoreFilterFocus = () => {
    const active = document.activeElement
    if (active === document.body || controlsRef.current?.closest('[role="dialog"]')?.contains(active)) {
      filterRef.current?.focus()
    }
  }
  // A resize can turn inline details into a dialog. Drop the old focus trap
  // immediately and leave the applied filters intact when details close.
  useEffect(() => {
    if (props.detailOverlayOpen) setFiltersOpened(false)
  }, [props.detailOverlayOpen])
  const touch = useMediaQuery('(pointer: coarse)', undefined, { getInitialValueInEffect: false })
  const filterDialog = props.compact || touch
  const filterPopover = !filterDialog && !props.detailOverlayOpen
  const categoryLabels = useChallengeCategoryLabelMap()
  const activeFilters = Number(props.hideSolved) + Number(props.category !== 'All') + Number(props.kind !== 'all')
  const categoryOptions = [
    { value: 'All', label: t('game.button.kind.all', 'All'), count: props.total },
    ...props.categories.map((item) => ({ ...item, label: categoryLabels.get(item.value)?.name ?? item.value })),
  ]
  const viewChoices = [
    ['cards', mdiViewGridOutline, t('interface.challenges.cards')],
    ['list', mdiFormatListBulleted, t('interface.challenges.list')],
    ['globe', mdiEarth, t('interface.challenges.globe')],
  ]
  const sortControl = (
    <Select
      label={t('game.arena.sort', 'Sort by')}
      value={props.sort}
      allowDeselect={false}
      comboboxProps={{ withinPortal: filterDialog }}
      onChange={(value) => {
        if (value) props.onSort(value as ChallengeSort)
      }}
      data={[
        { value: 'name', label: t('game.arena.sort_name', 'Name A–Z') },
        { value: 'score', label: t('game.arena.sort_points', 'Highest points') },
        { value: 'solves', label: t('game.arena.sort_solves', 'Most solves') },
      ]}
    />
  )
  const filterTitle = t('interface.challenges.filter_options')
  const filterButton = (
    <Button
      data-challenge-filters
      aria-haspopup="dialog"
      aria-expanded={filtersOpened && !props.detailOverlayOpen}
      ref={filterRef}
      onClick={() => setFiltersOpened((opened) => !opened)}
      className={classes.filterButton}
      variant={activeFilters ? 'filled' : 'default'}
      leftSection={<Icon path={mdiFilterVariant} size={0.8} aria-hidden="true" />}
    >
      {t('common.workspace.filters', 'Filters')}
      {activeFilters ? ` · ${activeFilters}` : ''}
    </Button>
  )
  const filterControls = (
    <Stack ref={controlsRef} gap="md">
      <Select
        id="challenge-category-filter"
        data-autofocus
        label={t('game.label.challenge_category', 'Category')}
        value={props.category}
        data={categoryOptions}
        allowDeselect={false}
        comboboxProps={{ withinPortal: filterDialog }}
        onChange={(value) => {
          if (value) props.onCategory(value as ChallengeCategory | 'All')
        }}
      />
      {props.kinds.length >= 2 && (
        <Select
          label={t('game.label.challenge_type', 'Challenge type')}
          value={props.kind}
          allowDeselect={false}
          comboboxProps={{ withinPortal: filterDialog }}
          onChange={(value) => {
            if (value) props.onKind(value as Kind)
          }}
          data={['all' as const, ...props.kinds].map((value) => ({
            value,
            label: t(`game.button.kind.${value}`, {
              defaultValue: { all: 'All', jeopardy: 'CTF', ad: 'A&D', koth: 'KotH' }[value],
            }),
          }))}
        />
      )}
      <div className={filterDialog ? undefined : classes.mobileSort}>{sortControl}</div>
      <Stack className={filterDialog ? undefined : classes.mobileOptions} gap="md">
        <NativeSelect
          id="challenge-view-picker"
          label={t('interface.challenges.view')}
          value={props.view}
          data={viewChoices.map(([value, , label]) => ({ value, label }))}
          onChange={(event) => props.onView(event.currentTarget.value as ChallengeView)}
        />
        {props.onWriteup && (
          <Button
            variant="default"
            leftSection={<Icon path={mdiFileUploadOutline} size={0.8} aria-hidden="true" />}
            onClick={() => {
              setFiltersOpened(false)
              window.requestAnimationFrame(() => {
                filterRef.current?.focus()
                props.onWriteup?.()
              })
            }}
          >
            {t('game.button.submit_writeup')}
          </Button>
        )}
      </Stack>
      <Button
        variant="subtle"
        onClick={() => {
          props.onReset()
          setFiltersOpened(false)
        }}
      >
        {t('common.workspace.reset_filters', 'Reset filters')}
      </Button>
    </Stack>
  )

  return (
    <div className={classes.toolbar} data-challenge-toolbar>
      <div className={classes.toolbarMain}>
        <SearchInput
          id="challenge-search"
          inputRef={props.searchRef}
          visibleLabel
          className={classes.search}
          label={t('common.workspace.search_challenges', 'Find a challenge')}
          placeholder={t('game.arena.search_placeholder', 'Name, ID or category')}
          value={props.search}
          onChange={props.onSearch}
        />
        <div className={classes.desktopSort}>{sortControl}</div>
        <div className={classes.desktopView}>
          <SegmentedControl
            name="challenge-view"
            role="radiogroup"
            aria-label={t('game.arena.view', 'Challenge view')}
            value={props.view}
            onChange={(value) => props.onView(value as ChallengeView)}
            className={classes.viewControl}
            data={viewChoices.map(([value, icon, label]) => ({
              value,
              label: (
                <Group component="span" gap={4} wrap="nowrap">
                  <Icon path={icon} size={0.75} aria-hidden="true" />
                  {label}
                </Group>
              ),
            }))}
          />
        </div>
        {/* Keep the focused trigger mounted when only the filter surface changes. */}
        <Popover
          middlewares={{ shift: { crossAxis: true, padding: 8 } }}
          opened={filterPopover && filtersOpened}
          onChange={filterPopover ? setFiltersOpened : undefined}
          withRoles={filterPopover}
          position="bottom-end"
          width="min(20rem, calc(100vw - 2rem))"
          trapFocus
          returnFocus={false}
          onExitTransitionEnd={restoreFilterFocus}
          withArrow
          withinPortal={false}
        >
          <Popover.Target>{filterButton}</Popover.Target>
          {filterPopover && (
            <Popover.Dropdown role="dialog" aria-label={filterTitle}>
              {filterControls}
            </Popover.Dropdown>
          )}
        </Popover>
        {filterDialog && !props.detailOverlayOpen && (
          <AccessibleModal
            title={filterTitle}
            opened={filtersOpened}
            onClose={() => setFiltersOpened(false)}
            returnFocus={false}
            onExitTransitionEnd={restoreFilterFocus}
            size="sm"
            centered
          >
            {filterControls}
          </AccessibleModal>
        )}
        {props.onWriteup && (
          <Button
            variant="default"
            className={classes.writeupButton}
            leftSection={<Icon path={mdiFileUploadOutline} size={0.8} aria-hidden="true" />}
            onClick={props.onWriteup}
          >
            {t('game.button.submit_writeup')}
          </Button>
        )}
      </div>
      <div className={classes.toolbarSecondary}>
        <Tabs
          autoContrast
          variant="pills"
          value={props.category}
          onChange={(value) => {
            if (value) props.onCategory(value as ChallengeCategory | 'All')
          }}
          classNames={{ root: classes.tabRoot, list: classes.tabList, tab: classes.tab }}
        >
          <Tabs.List data-challenge-category-tabs aria-label={t('game.label.challenge_category', 'Filter by category')}>
            {categoryOptions.map((item) => (
              <Tabs.Tab key={item.value} value={item.value}>
                {item.label} <span className={classes.categoryCount}>{item.count}</span>
              </Tabs.Tab>
            ))}
          </Tabs.List>
        </Tabs>
        <Group gap="xs" wrap="wrap" className={classes.resultCount}>
          <Switch
            checked={props.hideSolved}
            aria-label={t('game.arena.unsolved', 'Unsolved')}
            onChange={(event) => props.onHideSolved(event.currentTarget.checked)}
            label={t('game.arena.unsolved', 'Unsolved')}
            className={classes.unsolvedSwitch}
          />
          {props.category !== 'All' && (
            <Text size="xs" className={classes.mobileCategory}>
              {categoryLabels.get(props.category)?.name ?? props.category}
            </Text>
          )}
          <Text size="xs" c="dimmed" role="status">
            <span aria-hidden="true">
              <span className={classes.fullCount}>
                {t('common.workspace.challenge_count', '{{shown}} of {{total}} challenges', {
                  shown: props.shown,
                  total: props.total,
                })}
              </span>
              <span className={classes.compactCount}>
                {props.shown} / {props.total}
              </span>
            </span>
            <VisuallyHidden>
              {t('common.workspace.challenge_count', '{{shown}} of {{total}} challenges', {
                shown: props.shown,
                total: props.total,
              })}
            </VisuallyHidden>
          </Text>
          {props.shown > 0 && (props.search || activeFilters > 0) && (
            <Button variant="subtle" size="xs" onClick={props.onResetList}>
              {t('common.workspace.reset_filters', 'Reset filters')}
            </Button>
          )}
        </Group>
      </div>
    </div>
  )
}
