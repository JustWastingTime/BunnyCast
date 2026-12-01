'use strict';
/**
 * Manual / spotter source. Nothing runs on its own; the control room (or any
 * local tool posting to /api/ingest) drives the race. Always ban-safe: it
 * never touches the game.
 */
module.exports = function manualSource(ctx) {
  return {
    async start() {
      ctx.log('Manual spotting ready. Load a field, then mark finishes as they happen.');
    },
    async stop() {},
  };
};
