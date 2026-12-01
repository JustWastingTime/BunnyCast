'use strict';
/**
 * Race engine: turns a stream of position frames into a ranking.
 *
 * The key rule: once a runner crosses the
 * finish line, their place is LOCKED. Later frames for that runner (they keep
 * running after the line, decelerate, the source jitters, etc.) never change
 * the finish order. Runners crossing within the same frame are ordered by
 * their interpolated crossing time, not by how far past the line they are.
 */

const { EventEmitter } = require('events');

class RaceEngine extends EventEmitter {
  constructor() {
    super();
    this.reset();
  }

  reset() {
    this.race = null; // { id, name, track, distance, weather, ground }
    this.runners = new Map(); // id -> runner
    this.finishOrder = []; // runner ids, locked
    this.phase = 'idle'; // idle | gate | running | finished
    this.clock = 0;
    this.leaderId = null;
    this.events = [];
    this.version = 0;
  }

  /** Start a new race. runners: [{id, name, gate, trainer, club, style, color}] */
  startRace(race, runners) {
    this.reset();
    this.race = {
      id: race.id || `race-${Date.now()}`,
      name: race.name || 'Race',
      track: race.track || '',
      distance: Number(race.distance) || 2000,
      weather: race.weather || '',
      ground: race.ground || '',
    };
    runners.forEach((r, i) => {
      this.runners.set(String(r.id), {
        id: String(r.id),
        name: r.name || `Runner ${i + 1}`,
        gate: r.gate ?? i + 1,
        frame: r.frame ?? null,
        trainer: r.trainer || '',
        club: r.club || '',
        style: r.style || '',
        color: r.color || null,
        distance: 0,
        speed: 0,
        stamina: r.stamina ?? 100,
        lane: null,
        lastT: null,
        lastDistance: 0,
        startRank: null,
        finished: false,
        finishPlace: null,
        finishTime: null,
        skill: null,
        speedHistory: [],
      });
    });
    this.phase = 'gate';
    this._event('race', `${this.race.name} is about to start!`);
    this._changed();
  }

  /**
   * Feed one frame: { t: seconds, runners: [{id, distance, speed?, stamina?}] }
   * Unknown runner ids are ignored. Frames going back in time are ignored.
   */
  ingestFrame(frame) {
    if (!this.race || this.phase === 'finished') return;
    const t = Number(frame.t);
    if (!Number.isFinite(t) || t < this.clock) return;
    const D = this.race.distance;
    if (this.phase === 'gate') this.phase = 'running';
    this.clock = t;

    const crossers = [];
    for (const u of frame.runners || []) {
      const r = this.runners.get(String(u.id));
      if (!r) continue;
      // where to draw them on the tracker: keeps moving after the line, never affects ranking
      const td = Number(u.trackDistance ?? u.distance);
      if (Number.isFinite(td)) r.trackDistance = Math.max(r.trackDistance ?? 0, td);
      if (u.lane != null && r.finished) r.lane = Number(u.lane);
      if (r.finished) continue; // finished runners are frozen in the ranking
      const d = Number(u.distance);
      if (!Number.isFinite(d)) continue;
      const prevD = r.distance;
      const prevT = r.lastT ?? t;
      r.lastDistance = prevD;
      r.distance = Math.max(prevD, d); // positions never go backwards
      if (u.speed != null) r.speed = Number(u.speed);
      if (u.stamina != null) r.stamina = Number(u.stamina);
      if (u.lane != null) r.lane = Number(u.lane);
      r.lastT = t;
      // sample the chart about once per race-second, whatever the feed rate
      if (r.lastSampleT == null || t - r.lastSampleT >= 1) {
        r.lastSampleT = t;
        r.speedHistory.push(Math.round(r.speed * 10) / 10);
        if (r.speedHistory.length > 60) r.speedHistory.shift();
      }

      if (r.distance >= D) {
        // interpolate exact crossing time inside this frame
        const span = r.distance - prevD;
        const frac = span > 0 ? (D - prevD) / span : 1;
        const crossT = prevT + (t - prevT) * Math.min(1, Math.max(0, frac));
        crossers.push({ r, crossT });
      }
    }

    crossers
      .sort((a, b) => a.crossT - b.crossT || a.r.gate - b.r.gate)
      .forEach(({ r, crossT }) => this._lockFinish(r, crossT));

    this._updateLeader();
    this._recordStartRanks();
    this._checkAllFinished();
    this._changed();
  }

  /** Manual finish (from spotter / hotkey). Locks just like an automatic one. */
  markFinished(id, time = this.clock) {
    const r = this.runners.get(String(id));
    if (!r || r.finished || !this.race) return false;
    r.distance = Math.max(r.distance, this.race.distance);
    this._lockFinish(r, Number.isFinite(+time) ? +time : this.clock);
    this._checkAllFinished();
    this._changed();
    return true;
  }

  /** Undo the most recent finish (for spotter mistakes). */
  undoLastFinish() {
    const id = this.finishOrder.pop();
    if (!id) return false;
    const r = this.runners.get(id);
    r.finished = false;
    r.finishPlace = null;
    r.finishTime = null;
    r.distance = Math.min(r.distance, this.race.distance - 0.01);
    if (this.phase === 'finished') this.phase = 'running';
    this._event('undo', `Undid finish for ${r.name}`);
    this._changed();
    return true;
  }

  /** Manual running order for unfinished runners (screen-reading / spotter). */
  setRunningOrder(ids) {
    if (!this.race) return;
    const running = ids.map(String).filter((id) => {
      const r = this.runners.get(id);
      return r && !r.finished;
    });
    // spread fake distances so the ranking sorts as given
    const top = Math.max(...[...this.runners.values()].filter((r) => !r.finished).map((r) => r.distance), 0);
    running.forEach((id, i) => {
      const r = this.runners.get(id);
      r.distance = Math.min(this.race.distance - 0.01, Math.max(0, top - i * 0.5));
    });
    if (this.phase === 'gate') this.phase = 'running';
    this._updateLeader();
    this._recordStartRanks();
    this._changed();
  }

  setSkill(id, skillName, { quiet = false } = {}) {
    const r = this.runners.get(String(id));
    if (!r) return;
    r.skill = { name: skillName || 'Skill activated!', t: this.clock };
    if (!quiet) this._event('skill', skillName ? `${r.name} activated ${skillName}!` : `${r.name} used a skill!`, r.id);
    this._changed();
  }

  _lockFinish(r, crossT) {
    r.finished = true;
    r.finishPlace = this.finishOrder.length + 1;
    r.finishTime = Math.round(crossT * 1000) / 1000;
    this.finishOrder.push(r.id);
    if (r.finishPlace === 1) this._event('winner', `${r.name} wins!`, r.id);
    else this._event('finish', `${r.name} finishes #${r.finishPlace}`, r.id);
  }

  _checkAllFinished() {
    if (this.race && this.finishOrder.length === this.runners.size && this.phase !== 'finished') {
      this.phase = 'finished';
      this._event('race', 'All runners are home!');
    }
  }

  _updateLeader() {
    if (this.finishOrder.length) return; // leader is fixed once someone finished
    let best = null;
    for (const r of this.runners.values()) if (!best || r.distance > best.distance) best = r;
    if (!best || best.distance <= 0 || best.id === this.leaderId) return;
    const cur = this.runners.get(this.leaderId);
    // hysteresis: a new leader must be clearly ahead, so a photo-finish nose
    // bobbing back and forth doesn't spam "takes the lead!" pop-ups
    if (cur && best.distance - cur.distance < 0.5) return;
    this.leaderId = best.id;
    if (cur && this.clock - (this._lastLeaderEventAt ?? -Infinity) >= 3) {
      this._lastLeaderEventAt = this.clock;
      this._event('leader', `${best.name} takes the lead!`, best.id);
    }
  }

  _recordStartRanks() {
    if ([...this.runners.values()].some((r) => r.startRank != null)) return;
    if (this.clock < 3 && !this.finishOrder.length) return; // settle after the break
    this.ranking().forEach((row) => {
      this.runners.get(row.id).startRank = row.rank;
    });
  }

  /** Ordered ranking: locked finishers first (by place), then runners by distance. */
  ranking() {
    const finished = this.finishOrder.map((id) => this.runners.get(id));
    const running = [...this.runners.values()]
      .filter((r) => !r.finished)
      .sort((a, b) => b.distance - a.distance || a.gate - b.gate);
    const all = [...finished, ...running];
    const lead = running[0];
    const winner = finished[0];
    return all.map((r, i) => {
      const rank = i + 1;
      let gap = null;
      if (r.finished && winner && r !== winner) gap = { kind: 'time', value: +(r.finishTime - winner.finishTime).toFixed(2) };
      else if (!r.finished && lead && r !== lead) gap = { kind: 'meters', value: +(lead.distance - r.distance).toFixed(1) };
      return {
        id: r.id,
        rank,
        name: r.name,
        gate: r.gate,
        frame: r.frame,
        trainer: r.trainer,
        club: r.club,
        style: r.style,
        color: r.color,
        distance: +r.distance.toFixed(1),
        trackDistance: +Math.max(r.trackDistance ?? 0, r.distance).toFixed(2),
        speed: +r.speed.toFixed(1),
        lane: r.lane == null ? null : +r.lane.toFixed(3),
        stamina: Math.round(r.stamina),
        finished: r.finished,
        finishPlace: r.finishPlace,
        finishTime: r.finishTime,
        gap,
        change: r.startRank != null ? r.startRank - rank : 0,
        skill: r.skill,
        speedHistory: r.speedHistory.slice(-30),
      };
    });
  }

  snapshot() {
    return {
      version: this.version,
      phase: this.phase,
      clock: this.clock,
      race: this.race,
      leaderId: this.leaderId,
      ranking: this.race ? this.ranking() : [],
      events: this.events.slice(-12),
    };
  }

  _event(kind, text, runnerId = null) {
    this.events.push({ id: `${Date.now()}-${this.events.length}`, kind, text, runnerId, t: this.clock });
    if (this.events.length > 50) this.events.shift();
  }

  _changed() {
    this.version++;
    this.emit('change');
  }
}

module.exports = { RaceEngine };
