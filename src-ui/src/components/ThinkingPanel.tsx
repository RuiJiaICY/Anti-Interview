import React from 'react';
import { Check } from 'lucide-react';
import { MouseEventTracker } from './MouseEventTracker';
import '../styles/panels.css';

export type ThinkingStage = 'capturing' | 'extracting' | 'analyzing' | 'formatting' | 'done';

const STAGES: { key: ThinkingStage; label: string }[] = [
  { key: 'capturing', label: '截图中' },
  { key: 'extracting', label: '提取题目' },
  { key: 'analyzing', label: 'AI 分析中' },
  { key: 'formatting', label: '格式化中' },
];

interface ThinkingPanelProps {
  screenshot: string | null;
  thinking: boolean;
  thinkingStage: ThinkingStage;
}

function ThinkingPanelInner({ screenshot, thinking, thinkingStage }: ThinkingPanelProps) {
  const currentIdx = STAGES.findIndex((s) => s.key === thinkingStage);

  return (
    <MouseEventTracker>
    <div className="thinking-panel">
      {/* Only show screenshot thumbnail in captured state, not during thinking.
          Large base64 images in the DOM cause significant lag (experience issue #10). */}
      {screenshot && !thinking && (
        <img
          className="thinking-thumb"
          src={screenshot.startsWith('data:') ? screenshot : `data:image/jpeg;base64,${screenshot}`}
          alt="已捕获截图"
        />
      )}
      <div className="thinking-content">
        <div className="thinking-status">
          {thinking ? '思考中' : '已截图'}
          {thinking && (
            <span className="thinking-dots"><span /><span /><span /></span>
          )}
        </div>

        {/* Multi-stage progress */}
        {thinking && (
          <div className="thinking-progress">
            {STAGES.map((stage, idx) => {
              const isComplete = idx < currentIdx;
              const isActive = idx === currentIdx;
              return (
                <div
                  key={stage.key}
                  className={`thinking-step ${isComplete ? 'complete' : ''} ${isActive ? 'active' : ''} ${!isComplete && !isActive ? 'pending' : ''}`}
                >
                  <div className="thinking-step-dot">
                    {isComplete ? <Check size={8} /> : <span className="dot-inner" />}
                  </div>
                  <span className="thinking-step-label">{stage.label}</span>
                </div>
              );
            })}
            <div className="thinking-progress-bar">
              <div
                className="thinking-progress-fill"
                style={{ width: `${Math.min(((currentIdx + 0.5) / STAGES.length) * 100, 100)}%` }}
              />
            </div>
          </div>
        )}
      </div>
    </div>
    </MouseEventTracker>
  );
}

export const ThinkingPanel = React.memo(ThinkingPanelInner);
