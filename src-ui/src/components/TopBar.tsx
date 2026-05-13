import React from 'react';
import { Camera, Eye, EyeOff, Mic, MicOff, Play, Settings, Zap } from 'lucide-react';
import { MouseEventTracker } from './MouseEventTracker';
import { MOD } from './shared';
import '../styles/topbar.css';
import '../styles/audio.css';

export interface Toast {
  text: string;
  level: 'error' | 'warning' | 'info' | 'accent';
}

interface TopBarProps {
  status: string;
  statusType: 'ready' | 'thinking' | 'error';
  visible: boolean;
  audioActive: boolean;
  toast: Toast | null;
  onScreenshot: () => void;
  onSolve: () => void;
  onToggleVisibility: () => void;
  onAudioToggle: () => void;
  onSettingsToggle: () => void;
}

function TopBarInner({
  status,
  statusType,
  visible,
  audioActive,
  toast,
  onScreenshot,
  onSolve,
  onToggleVisibility,
  onAudioToggle,
  onSettingsToggle,
}: TopBarProps) {

  return (
    <MouseEventTracker>
    <div className="topbar">
      {/* Left group: logo + divider, anchored to the left of the bar */}
      <div className="topbar-side topbar-side-left">
        <div className="topbar-logo">
          <div className="icon">
            <Zap size={12} color="#fff" />
          </div>
          <span className="name">AntiInterview</span>
        </div>
        <div className="topbar-divider" />
      </div>

      {/* Center group: 4 action buttons, perfectly centered horizontally */}
      <div className="topbar-actions">
        <button className="topbar-btn" onClick={onScreenshot}>
          <Camera size={13} />
          截图
          <span className="kbd">{MOD}H</span>
        </button>
        <button
          className={`topbar-btn ${audioActive ? 'audio-active' : ''}`}
          onClick={onAudioToggle}
        >
          {audioActive ? (
            <>
              <span className="audio-rec-dot" />
              <MicOff size={13} />
            </>
          ) : (
            <Mic size={13} />
          )}
          音频
          <span className="kbd">{MOD}A</span>
        </button>
        <button className="topbar-btn resolve-cta" onClick={onSolve}>
          <Play size={13} fill="currentColor" />
          解题
          <span className="kbd">{MOD}Enter</span>
        </button>
        <button className="topbar-btn" onClick={onToggleVisibility}>
          {visible ? <EyeOff size={13} /> : <Eye size={13} />}
          显示/隐藏
          <span className="kbd">{MOD}M</span>
        </button>
      </div>

      {/* Right group: status text + settings, anchored to the right of the bar */}
      <div className="topbar-side topbar-side-right">
        <div className="topbar-status-area">
          {toast ? (
            <span className={`topbar-toast ${toast.level}`} key={toast.text}>
              <span className="topbar-toast-dot" />
              {toast.text}
            </span>
          ) : status ? (
            <span className={`topbar-state ${statusType}`}>{status}</span>
          ) : null}
        </div>
        <div className="topbar-right-actions">
          <button className="topbar-btn" onClick={onSettingsToggle}>
            <Settings size={13} />
          </button>
        </div>
      </div>
    </div>
    </MouseEventTracker>
  );
}

export const TopBar = React.memo(TopBarInner);
