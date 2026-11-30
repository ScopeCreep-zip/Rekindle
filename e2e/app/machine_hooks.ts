import { refuseLockedSession } from "./machine.ts";

// WebdriverIO logs errors from its config hooks and can continue the run.
// Mocha root hooks make a locked desktop fail the spec itself.
export const mochaHooks = {
  beforeAll() {
    refuseLockedSession("before app specs");
  },
  beforeEach() {
    refuseLockedSession("before test");
  },
  afterEach() {
    refuseLockedSession("after test");
  },
};
