//! A community's automod rules (plan E3.1 F3, D26).

use std::future::{ready, Future};

use rekindle_ipc::protocol::community::members::{AutomodRuleDelete, AutomodRuleSet, AutomodRules};
use rekindle_ipc::protocol::{Answer, Handle};

use super::Communities;
use crate::daemon::dispatch::runtime_refused;
use crate::host::adapters::governance::automod_rules::AutoModRuleEdit;

impl Handle<AutomodRules> for Communities<'_> {
    fn handle(&self, r: AutomodRules) -> impl Future<Output = Answer<AutomodRules>> + Send {
        ready(self.anchor(&r.community).and_then(|community| {
            self.governance()
                .automod_rules(&community)
                .map_err(|e| runtime_refused(&e, "automod rules"))
        }))
    }
}

impl Handle<AutomodRuleSet> for Communities<'_> {
    async fn handle(&self, r: AutomodRuleSet) -> Answer<AutomodRuleSet> {
        let community = self.anchor(&r.community)?;
        let edit = AutoModRuleEdit {
            rule_id: r.rule_id,
            name: r.name,
            enabled: r.enabled,
            keywords: r.keywords,
            regex_patterns: r.regex_patterns,
            action: r.action,
        };
        self.governance()
            .set_automod_rule(&community, edit)
            .await
            .map_err(|e| runtime_refused(&e, "automod rule set"))
    }
}

impl Handle<AutomodRuleDelete> for Communities<'_> {
    async fn handle(&self, r: AutomodRuleDelete) -> Answer<AutomodRuleDelete> {
        let community = self.anchor(&r.community)?;
        self.governance()
            .delete_automod_rule(&community, &r.rule_id)
            .await
            .map_err(|e| runtime_refused(&e, "automod rule delete"))
    }
}
