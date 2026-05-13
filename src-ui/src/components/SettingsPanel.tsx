import React, { useState } from 'react';
import { MouseEventTracker } from './MouseEventTracker';
import { MOD } from './shared';
import '../styles/settings.css';

const SUPPORTED_LANGUAGES = [
  'C++', 'Java', 'Python3', 'Python', 'JavaScript', 'TypeScript', 'C#', 'C',
  'Go', 'Kotlin', 'Swift', 'Rust', 'Ruby', 'PHP', 'Dart', 'Scala', 'Cangjie',
] as const;

interface SettingsPanelProps {
  programmingLanguage: string;
  maxHistoryRounds: number;
  onSetProgrammingLanguage: (lang: string) => void;
  onSetMaxHistoryRounds: (rounds: number) => void;
  onClose: () => void;
}

const SHORTCUTS = [
  { label: '截图', key: `${MOD}+H` },
  { label: '解题', key: `${MOD}+Enter` },
  { label: '音频', key: `${MOD}+A` },
  { label: '切换显示', key: `${MOD}+M` },
  { label: '删除片段', key: `${MOD}+D` },
  { label: '清除', key: `${MOD}+R` },
  { label: '主题', key: `${MOD}+5` },
  { label: '透明度-', key: `${MOD}+[` },
  { label: '透明度+', key: `${MOD}+]` },
  { label: '缩小', key: `${MOD}+8` },
  { label: '放大', key: `${MOD}+9` },
  { label: '退出', key: `${MOD}+Q` },
];

function SettingsPanelInner({
  programmingLanguage,
  maxHistoryRounds,
  onSetProgrammingLanguage,
  onSetMaxHistoryRounds,
  onClose,
}: SettingsPanelProps) {
  const [langOpen, setLangOpen] = useState(false);
  const appVersion = __APP_VERSION__ ?? '';

  return (
    <MouseEventTracker>
      <div className="settings-panel">
        {appVersion && (
          <div className="settings-version-header">AntiInterview v{appVersion}</div>
        )}

        <div className="settings-section-title">快捷键</div>
        {SHORTCUTS.map((s) => (
          <div className="settings-shortcut-row" key={s.label}>
            <span className="settings-shortcut-label">{s.label}</span>
            <span className="settings-kbd">{s.key}</span>
          </div>
        ))}

        <div className="settings-divider" />

        <div className="settings-section-title">编程语言</div>
        <div className="settings-lang-row">
          <span className="settings-lang-label">代码语言</span>
          <div className="settings-lang-selector">
            <button
              type="button"
              className="settings-lang-btn clickable"
              onMouseDown={(e) => { e.stopPropagation(); setLangOpen(!langOpen); }}
            >
              {programmingLanguage} ▾
            </button>
            {langOpen && (
              <div className="settings-lang-dropdown">
                {SUPPORTED_LANGUAGES.map((lang) => (
                  <button
                    key={lang}
                    type="button"
                    className={`settings-lang-option clickable${lang === programmingLanguage ? ' active' : ''}`}
                    onMouseDown={(e) => {
                      e.stopPropagation();
                      onSetProgrammingLanguage(lang);
                      setLangOpen(false);
                    }}
                  >
                    {lang}
                  </button>
                ))}
              </div>
            )}
          </div>
        </div>
        <div className="settings-lang-hint">解题代码将使用选定的语言</div>

        <div className="settings-divider" />

        <div className="settings-section-title">音频设置</div>
        <div className="settings-lang-row">
          <span className="settings-lang-label">记忆轮次</span>
          <div className="settings-rounds-control">
            <button
              className="settings-rounds-btn"
              onClick={() => onSetMaxHistoryRounds(maxHistoryRounds - 1)}
              disabled={maxHistoryRounds <= 0}
              type="button"
            >
              -
            </button>
            <span className="settings-rounds-value">{maxHistoryRounds}</span>
            <button
              className="settings-rounds-btn"
              onClick={() => onSetMaxHistoryRounds(maxHistoryRounds + 1)}
              disabled={maxHistoryRounds >= 10}
              type="button"
            >
              +
            </button>
          </div>
        </div>

        <div className="settings-divider" />

        <div className="settings-footer">
          <button
            onClick={onClose}
            style={{
              marginLeft: 12,
              background: 'none',
              border: '1px solid var(--border-subtle)',
              borderRadius: 4,
              color: 'var(--text-muted)',
              fontSize: 9,
              padding: '2px 8px',
              cursor: 'pointer',
            }}
          >
            ✕
          </button>
        </div>
      </div>
    </MouseEventTracker>
  );
}

export const SettingsPanel = React.memo(SettingsPanelInner);
