import { useEffect, useId, useRef, useState } from 'react'
import type { KeyboardEvent } from 'react'
import { Check, ChevronDown, ScanLine, Search } from 'lucide-react'
import { capabilityKey } from './model'
import type { Capability } from './model'
import { displayFormat } from './i18n'
import type { Translate } from './i18n'

export function FormatPicker({ targets, value, onChange, t }: {
  targets: Capability[]; value: string; onChange: (value: string) => void; t: Translate
}) {
  const id = useId()
  const trigger = useRef<HTMLButtonElement>(null)
  const search = useRef<HTMLInputElement>(null)
  const active = useRef<HTMLLIElement>(null)
  const [expanded, setExpanded] = useState(false)
  const [query, setQuery] = useState('')
  const [position, setPosition] = useState(0)
  const selected = targets.find((target) => capabilityKey(target) === value)
  const filtered = targets.filter((target) => {
    const words = [target.output, displayFormat(target.output, t), t(target.category)].join(' ').toLowerCase()
    return words.includes(query.trim().toLowerCase())
  })
  const open = expanded && targets.length > 0
  const index = Math.min(position, Math.max(0, filtered.length - 1))

  useEffect(() => { if (open) search.current?.focus() }, [open])
  useEffect(() => { if (open) active.current?.scrollIntoView({ block: 'nearest' }) }, [open, index])

  function show() {
    setQuery('')
    setPosition(Math.max(0, targets.findIndex((target) => capabilityKey(target) === value)))
    setExpanded(true)
  }

  function close(focus: boolean) {
    setExpanded(false)
    if (focus) trigger.current?.focus()
  }

  function choose(target: Capability) {
    onChange(capabilityKey(target))
    close(true)
  }

  function onSearchKey(event: KeyboardEvent<HTMLInputElement>) {
    if (event.key === 'Escape') {
      event.preventDefault()
      close(true)
    } else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault()
      setPosition(Math.min(Math.max(0, index + (event.key === 'ArrowDown' ? 1 : -1)), Math.max(0, filtered.length - 1)))
    } else if (event.key === 'Enter' && filtered[index]) {
      event.preventDefault()
      choose(filtered[index])
    }
  }

  return <div className="format-picker" onBlur={(event) => {
    if (!event.currentTarget.contains(event.relatedTarget)) close(false)
  }}>
    <label id={id + '-label'} htmlFor={id + '-trigger'}>{t('outputFormat')}</label>
    <button type="button" ref={trigger} id={id + '-trigger'} className="format-trigger"
      disabled={!targets.length} aria-haspopup="listbox" aria-expanded={open}
      aria-controls={open ? id + '-list' : undefined}
      onClick={() => open ? close(false) : show()}
      onKeyDown={(event) => {
        if (!open && (event.key === 'ArrowDown' || event.key === 'ArrowUp')) {
          event.preventDefault()
          show()
        }
      }}>
      <ScanLine size={17} aria-hidden="true" />
      <span>{selected ? displayFormat(selected.output, t) : t('formatPlaceholder')}</span>
      <ChevronDown size={16} className="format-arrow" aria-hidden="true" />
    </button>
    {open && <div className="format-popover">
      <div className="format-search">
        <Search size={16} aria-hidden="true" />
        <input role="combobox" aria-label={t('formatSearch')} aria-expanded="true" aria-autocomplete="list"
          aria-controls={id + '-list'} aria-activedescendant={filtered.length ? id + '-option-' + index : undefined}
          ref={search} type="search" value={query} placeholder={t('formatSearch')}
          onChange={(event) => { setQuery(event.target.value); setPosition(0) }} onKeyDown={onSearchKey} />
      </div>
      <ul className="format-results" id={id + '-list'} role="listbox" aria-labelledby={id + '-label'}>
        {filtered.map((target, itemIndex) => {
          const key = capabilityKey(target)
          return <li key={key} id={id + '-option-' + itemIndex} role="option" aria-selected={value === key}
            className={itemIndex === index ? 'active-option' : ''} ref={itemIndex === index ? active : undefined}
            onMouseEnter={() => setPosition(itemIndex)} onMouseDown={(event) => event.preventDefault()} onClick={() => choose(target)}>
            <span className="option-name">{displayFormat(target.output, t)}</span><small>{t(target.category)}</small>
            {value === key && <Check size={15} aria-hidden="true" />}
          </li>
        })}
      </ul>
      {!filtered.length && <p className="format-empty">{t('noFormats')}</p>}
    </div>}
  </div>
}
