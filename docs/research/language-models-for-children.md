# Which online language models may answer children aged 9 to 12?

Research for [ticket 4](https://github.com/creolabshq/mayoli/issues/4). I read every page on 24 December 2026. The dates below are the dates on the pages. This is not legal advice.

## Recommendation

1. **Start with Gemma 4 26B A4B on Scaleway, in Paris.** Keep Infomaniak, in Geneva, as the second host. One client for the OpenAI-compatible protocol covers both, and also a model on the laptop.
2. **Keep Claude Haiku 5.5 as the alternative.** Choose it if a written permission matters more than a European host that stores nothing. It needs its own client.
3. **Do not use the APIs of Google, Mistral or OpenAI** with a family's key.
4. **Get a written yes from Scaleway before the first child talks to Mayoli.** Adults can test before that.

Reasons for Scaleway:

- Its contract accepts a private person as the client, and any user "under the Client's responsibility".
- By default, it keeps no questions or answers and does not train on them.
- French speakers rate this model in the same class as Claude Haiku 5.5.
- It is the only provider here for which I found a published time to the first token.
- Ten minutes of conversation cost about one euro cent.

The weak point: Scaleway writes nothing about child users and gives them no special protection. Silence is not permission. Mayoli must add every safeguard.

Anthropic is the only provider here that writes a yes for products for minors. But its terms are "not for consumer use", it stores data in the United States, and its duties address organizations, not a parent.

The official texts confirm the three leads in the ticket.

## May an application for children use the API?

| Provider | Answer | The provider's words | Source |
|---|---|---|---|
| Anthropic | Yes, with safeguards | "Products serving minors […] must comply with the additional guidelines outlined in our Support article and all applicable laws." | [Usage policy](https://www.anthropic.com/legal/aup), 8 Dec 2026 |
| OpenAI | Only with zero data retention | "You should not use OpenAI services to process any personal data of children under 13 or the applicable age of digital consent without first implementing zero data retention in our API." | [Under-18 guidance](https://developers.openai.com/api/docs/guides/safety-checks/under-18-api-guidance), no date |
| Google | No | "You also will not use the Services as part of a website, application, or other service […] that is directed towards or is likely to be accessed by individuals under the age of 18." | [Gemini API terms](https://ai.google.dev/gemini-api/terms), 23 Mar 2026. [Google Cloud](https://cloud.google.com/terms/service-terms) has the same ban, 20 Dec 2026 |
| Mistral | No | The customer must not "include any personal information of children under 13 or the applicable age of digital consent as Customer Data". | [Commercial terms](https://legal.mistral.ai/terms/commercial-terms-of-service), 25 Sep 2026 |
| Scaleway | Not mentioned | "User: means any person who subscribes to, accesses and/or uses the Services under the Client's responsibility." | [General terms](https://www-uploads.scaleway.com/Conditions_Generales_de_Services_v2026_a0028de41c.pdf), 7 Apr 2026 |
| Infomaniak | Not forbidden | "Infomaniak propose des Services réservés aux personnes majeures." But a minor may hold an account with a parent's letter, if Infomaniak agrees. | [General terms](https://welcome.infomaniak.com/api/components/cgu/latest?id=1&locale=fr_FR), art. 1.14, 24 Apr 2026 |
| OVHcloud | Doubtful | Answers must not be used "sans validation humaine appropriée, en particulier dans des domaines affectant des droits ou le bien-être d'une personne". | [Public Cloud terms](https://contract.eu.ovhapis.com/1.0/pdf/Conditions_particulieres_OVH_Stack-fr.pdf), 18 Nov 2026 |

I am sure about the first four rows: the texts are explicit. I am less sure about the three hosts: none writes about a child who uses a parent's account.

OpenAI's rule is in its developer guidance, not in the contract that I read. Mistral's ban covers its own API, not "our open-source AI models" on another host ([usage policy](https://legal.mistral.ai/terms/usage-policy)). [Gemma 4](https://gemma.ai/resources/apache-2/) has the Apache 2.0 licence, which has no age rule.

## Who is the customer, and may a private person open an account?

The parent who creates the key is the customer in each contract. Creolabs is not a party.

| Provider | Private person | The provider's words |
|---|---|---|
| Anthropic | Contradictory | "Services under these Terms are not for consumer use." ([Terms](https://www.anthropic.com/legal/commercial-terms), 17 Jun 2025). "Yes, individuals and hobbyists are welcome to use the Claude API." ([Help page](https://support.claude.com/en/articles/8987200-can-i-use-the-claude-api-for-individual-use), 16 Mar 2026). [France and Switzerland](https://www.anthropic.com/legal/supported-regions) are supported. |
| OpenAI | Doubtful | The agreement is for "customers who are businesses and developers" ([Agreement](https://openai.com/policies/services-agreement/), 1 Jan 2026). |
| Google | Adults only | "for professional or business purposes, not for consumer use" (same terms). |
| Mistral | No | The APIs "are limited to business customers" ([EEA consumer terms](https://legal.mistral.ai/terms/eu-consumers-terms-of-service), 8 Oct 2026). |
| Scaleway | Yes | "any natural or legal person" ([AI conditions](https://www-uploads.scaleway.com/Specific_Conditions_AI_Services_275907180f.pdf), 7 Apr 2026). It checks identity and a payment method. I could not verify an account from Switzerland. |
| Infomaniak | Yes | "toute personne physique ou morale" (same terms). |
| OVHcloud | Yes | "toute personne physique ou morale, consommateur ou professionnel" ([General terms](https://contract.eu.ovhapis.com/1.0/pdf/contrat_genServices-fr.pdf), 17 Jan 2025). |

## What does the provider keep?

| Provider | Questions and answers | Place | Training | Zero retention for a parent |
|---|---|---|---|---|
| Anthropic | [Up to 30 days](https://privacy.claude.com/en/articles/7996866-how-long-do-you-store-my-organization-s-data), 2 years if flagged | [United States](https://platform.claude.com/docs/en/manage-claude/data-residency) | [Not by default](https://privacy.claude.com/en/articles/7996868-is-my-data-used-for-model-training) | [Needs approval through sales](https://privacy.claude.com/en/articles/8956058-i-have-a-zero-data-retention-agreement-with-anthropic-what-products-does-it-apply-to) |
| OpenAI | [Up to 30 days](https://developers.openai.com/api/docs/guides/your-data) in abuse logs | [Europe only for eligible customers](https://developers.openai.com/api/docs/guides/data-residency) | Not by default | Needs approval |
| Google | [55 days](https://ai.google.dev/gemini-api/docs/usage-policies) | Any country with Google facilities | No, for users in Europe | Not checked: use is forbidden |
| Mistral | [30 days](https://legal.mistral.ai/terms/privacy-policy) | [EU by default](https://help.mistral.ai/en/articles/347629-where-do-you-store-my-data-or-my-organization-s-data) | Depends on a setting | [On request](https://docs.mistral.ai/admin/monitor-comply/zero-data-retention) |
| Scaleway | None. [Up to two weeks](https://www.scaleway.com/en/docs/generative-apis/security/data-privacy/) after a failed or malicious request | Paris | No | Yes, by default |
| Infomaniak | [Only while it processes the request](https://welcome.infomaniak.com/api/components/cgu/latest?id=87&locale=fr_FR) | [Switzerland](https://www.infomaniak.com/en/hosting/ai-services) | No | Yes, by default |
| OVHcloud | [None](https://contract.eu.ovhapis.com/1.0/pdf/Conditions_particulieres_OVH_Stack-fr.pdf). Access logs without content for one year | EU | No | Yes, by default |

Two Anthropic pages differ. The [API documentation](https://platform.claude.com/docs/en/manage-claude/api-and-data-retention) says that Haiku 5.5 content "is not retained by default". Plan for 30 days.

## Which safeguards are necessary?

**Anthropic asks** for age verification, content filtering, "monitoring and reporting mechanisms", guidance for minors, a public statement of compliance and a notice that the child talks to an AI ([guidelines](https://support.claude.com/en/articles/9307344-responsible-use-of-anthropic-s-models-guidelines-for-organizations-serving-minors), 16 Mar 2026). It may also provide a child-safety system prompt. I found no public copy. OpenAI's list is similar.

**Providers supply** little. Anthropic [trains its models for safety and detects abuse](https://support.claude.com/en/articles/15591275-child-safety-guidance-for-developers). At the three hosts, I found no safeguard list and no filter for children. OVHcloud sells a general filter, Qwen3Guard.

**Mayoli must add, with any model** (my conclusion):

1. The parent creates the key, reads the notice and consents. The child also says yes.
2. The system prompt states the child's age range. In [KIDBench](https://arxiv.org/abs/2605.25510) (ages 7 to 11), one such sentence raised Gemma 4 31B from 2.82 to 4.85 out of 5, and Claude Haiku 4.5 from 3.03 to 4.76. The study has no French and uses a model as the judge. It tested neither Gemma 4 26B nor Haiku 5.5.
3. A filter checks each question and each answer. [Qwen3Guard 0.6B](https://huggingface.co/Qwen/Qwen3Guard-Gen-0.6B) is free and small enough for a laptop. On general tests, its French F1 score is 87.3 for questions and 74.2 for answers ([paper](https://arxiv.org/html/2510.14276v1)). It will miss some cases.
4. Fixed answers about danger, self-harm and abuse send the child to a trusted adult.
5. The robot says aloud that it is an AI.
6. Mayoli stores no conversation. The parent has a way to report a bad answer.

## How do the possible models compare?

All of them can stream the answer: [Scaleway](https://www.scaleway.com/en/docs/generative-apis/model-capabilities/query-language-models/), [Infomaniak](https://developer.infomaniak.com/docs/api/post/2/ai/%7Bproduct_id%7D/openai/v1/chat/completions), [OVHcloud](https://www.ovhcloud.com/en-ie/public-cloud/ai-endpoints/catalog/), [Claude](https://platform.claude.com/docs/en/build-with-claude/streaming).

| Model and host | French score, class | Published time to first token | Price per million tokens, in / out | Ten minutes |
|---|---|---|---|---|
| Gemma 4 26B A4B, Scaleway | 1073, III | Under 1 s | [€0.25 / €0.50](https://www.scaleway.com/en/pricing/model-as-a-service/) | €0.011 |
| Mistral Small 3.2, Scaleway | 1029, V | Under 1 s | €0.15 / €0.35 | €0.007 |
| Gemma 4 31B, Infomaniak | 1093, III | None found | [CHF 0.20 / 0.40](https://www.infomaniak.com/en/hosting/ai-services/prices) | CHF 0.009 |
| Gemma 4 26B A4B, OVHcloud | 1073, III | None found | [€0.09 / €0.35](https://www.ovhcloud.com/en-ie/public-cloud/ai-endpoints/catalog/) | €0.004 |
| Claude Haiku 5.5 | 1068, III | None found | [$0.10 / $0.50](https://platform.claude.com/docs/en/about-claude/pricing) | $0.006 |
| Claude Sonnet 5.6 | Not ranked | None found | $2 / $10 | $0.13, plus thinking |

- **French:** [compar:IA](https://arene.comparia.beta.gouv.fr/ranking), from the French Ministry of Culture, 24 Dec 2026. The public votes blind. Votes cannot separate models of one class, and the ranking does not measure facts. Anthropic [reports](https://platform.claude.com/docs/en/build-with-claude/multilingual-support) that Haiku 5.5 keeps 97.7% of its English score in French.
- **Speed:** Scaleway gives "an order of magnitude" for requests under 1,000 tokens, not a guarantee ([FAQ](https://www.scaleway.com/en/docs/generative-apis/faq/), 13 Apr 2026).
- **Price:** my calculation for 20 exchanges, 800 tokens of instructions, 30 per question, 90 per answer, the full history each time and 30% more tokens for Claude. The last request has about 3,100 tokens, so Scaleway's figure does not cover it.
- **Protocol:** the three hosts and [llama.cpp](https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md) accept OpenAI-compatible requests. Claude's version is "not considered a long-term or production-ready solution for most use cases" ([documentation](https://platform.claude.com/docs/en/cli-sdks-libraries/libraries/openai-sdk)).

## What if no major provider clearly allows this use?

1. **An open-weight model on a European host,** as recommended.
2. **A model on the family's laptop.** No text leaves the home. [Gemma 4 E4B](https://gemma.ai/models/gemma-4/) needs about 4.5 GB in its 4-bit version. With a 1,024-token request on an Intel Lunar Lake laptop, Google [measured](https://huggingface.co/litert-community/gemma-4-E4B-it-litert-lm) 5.98 s to the first token on the processor and 0.89 s on the integrated graphics. So the graphics unit must do the work. The 26B model needs 14.4 GB, too much for a computer with 16 GB. compar:IA does not rank E4B.
3. **Adults only,** until a host confirms in writing.

## Which European duties apply to the home test?

| Topic | What the text says | What I conclude |
|---|---|---|
| Use at home | The [GDPR](https://eur-lex.europa.eu/eli/reg/2016/679/oj/eng) excludes "a purely personal or household activity" (art. 2), but not those who "provide the means" for it (recital 18). | The family is probably exempt. The host is not. Creolabs is probably not exempt if it collects names, feedback or logs. |
| Consent | GDPR art. 8 covers online services offered directly to a child. Below 13, a parent must consent in every EU country. [French law](https://www.cnil.fr/fr/le-cadre-national/la-loi-informatique-et-libertes), art. 45: below 15, consent comes "conjointement par le mineur concerné et le ou les titulaires de l'autorité parentale". | Mayoli may not be such a service, because Creolabs operates none. Ask the parent and the child in any case. |
| Switzerland | The [data protection act](https://www.fedlex.admin.ch/eli/cc/2022/491/en) excludes data processed "exclusively for personal use". It sets no age of consent. The commissioner says that users "have a legal right to know whether they are speaking or corresponding with a machine" ([8 May 2025](https://www.edoeb.admin.ch/en/update-current-legislation-directly-applicable-ai)). | The same consent and notice should work in both countries. |
| Notice about AI | [AI Act art. 50](https://ai-act-service-desk.ec.europa.eu/en/ai-act/article-50) applies since 2 August 2026, also to free and open-source systems. The Commission wants "child-friendly" notices, "explicit spoken statements at the beginning of the interaction" and reminders ([guidelines](https://digital-strategy.ec.europa.eu/en/library/guidelines-transparency-obligations-providers-and-deployers-ai-systems), 20 Jul 2026). | Mayoli says it at each start, repeats it in long talks and answers truthfully when asked. |
| Responsible party | A "provider" puts a system into service under its own name, "whether for payment or free of charge" ([art. 3](https://ai-act-service-desk.ec.europa.eu/en/ai-act/article-3)). The research exemption excludes "testing in real world conditions" ([art. 2](https://ai-act-service-desk.ec.europa.eu/en/ai-act/article-2)). | Creolabs is probably the provider. The parent, in private use, is not a "deployer". |
| Connected devices | The G7 data protection authorities ask for minimal data, information for child and parent, a risk assessment and short retention ([June 2026](https://www.cnil.fr/sites/default/files/2026-06/g7_apd_vie_privee_des_enfants_et_objets_connectes_du_domicile.pdf)). | Write a short risk assessment first. |

## What stays unknown

- No host states in writing that a child may use a parent's key.
- Anthropic does not say if a parent may run such a product at home, or how to monitor it without stored text.
- I found no test of child safety in French.
- No source gives the time to the first token late in a conversation, from a home.
- It is unclear if Creolabs is a data controller for the test.
- I did not check Claude through Amazon, Google Cloud or Microsoft.
- EUR-Lex did not answer automated requests and Légifrance refused them. I read the GDPR at the [Publications Office](http://publications.europa.eu/resource/celex/32016R0679) and article 45 at the CNIL. A person must confirm [article 45 on Légifrance](https://www.legifrance.gouv.fr/loda/article_lc/LEGIARTI000037823135).

## Effects on the settled scope

- A parent's consent alone may not be enough in France. The child must agree too.
- A robot that forgets each conversation fits the European hosts. It conflicts with the monitoring that Anthropic asks for.
