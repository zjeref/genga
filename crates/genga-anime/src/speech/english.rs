//! How English is said: letter-to-sound rules in the spirit of the classic context rules, and the common
//! words that break them. A mouth needs the vowels and the lip closures right, not the accent.

/// words that no rule gets right
const WORDS: &str = "
a:AH an:AE_N and:AE_N_D are:AA_R was:W_AA_Z were:W_ER have:HH_AE_V has:HH_AE_Z had:HH_AE_D is:IH_Z his:HH_IH_Z of:AH_V to:T_UW do:D_UW
does:D_AH_Z done:D_AH_N doing:D_UW_IH_NG gone:G_AO_N give:G_IH_V live:L_IH_V love:L_AH_V come:K_AH_M coming:K_AH_M_IH_NG some:S_AH_M
one:W_AH_N once:W_AH_N_S two:T_UW who:HH_UW whom:HH_UW_M whose:HH_UW_Z people:P_IY_P_AH_L because:B_IH_K_AO_Z friend:F_R_EH_N_D friends:F_R_EH_N_D_Z
said:S_EH_D says:S_EH_Z your:Y_AO_R you:Y_UW you're:Y_AO_R yours:Y_AO_R_Z hello:HH_AH_L_OW hi:HH_AY hey:HH_EY they:DH_EY their:DH_EH_R there:DH_EH_R they're:DH_EH_R
the:DH_AH this:DH_IH_S that:DH_AE_T these:DH_IY_Z those:DH_OW_Z then:DH_EH_N than:DH_AE_N them:DH_EH_M thus:DH_AH_S though:DH_OW although:AO_L_DH_OW thought:TH_AO_T through:TH_R_UW
with:W_IH_DH without:W_IH_DH_AW_T what:W_AH_T where:W_EH_R when:W_EH_N why:W_AY which:W_IH_CH how:HH_AW now:N_AW down:D_AW_N town:T_AW_N brown:B_R_AW_N crown:K_R_AW_N power:P_AW_ER tower:T_AW_ER
know:N_OW known:N_OW_N knew:N_UW own:OW_N grown:G_R_OW_N show:SH_OW slow:S_L_OW tomorrow:T_AH_M_AA_R_OW could:K_UH_D would:W_UH_D should:SH_UH_D
i'm:AY_M i'll:AY_L i've:AY_V i'd:AY_D we'll:W_IY_L we're:W_IY_R we've:W_IY_V it's:IH_T_S don't:D_OW_N_T won't:W_OW_N_T can't:K_AE_N_T didn't:D_IH_D_AH_N_T isn't:IH_Z_AH_N_T wasn't:W_AA_Z_AH_N_T doesn't:D_AH_Z_AH_N_T couldn't:K_UH_D_AH_N_T let's:L_EH_T_S that's:DH_AE_T_S what's:W_AH_T_S there's:DH_EH_R_Z he's:HH_IY_Z she's:SH_IY_Z
my:M_AY by:B_AY buy:B_AY goodbye:G_UH_D_B_AY bye:B_AY eye:AY eyes:AY_Z be:B_IY been:B_IH_N being:B_IY_IH_NG he:HH_IY she:SH_IY we:W_IY me:M_IY see:S_IY sea:S_IY
any:EH_N_IY many:M_EH_N_IY anything:EH_N_IY_TH_IH_NG anyone:EH_N_IY_W_AH_N everyone:EH_V_R_IY_W_AH_N everything:EH_V_R_IY_TH_IH_NG every:EH_V_R_IY very:V_EH_R_IY never:N_EH_V_ER ever:EH_V_ER even:IY_V_AH_N over:OW_V_ER
again:AH_G_EH_N against:AH_G_EH_N_S_T away:AH_W_EY always:AO_L_W_EY_Z also:AO_L_S_OW all:AO_L ball:B_AO_L call:K_AO_L fall:F_AO_L small:S_M_AO_L wall:W_AO_L tall:T_AO_L walk:W_AO_K talk:T_AO_K
good:G_UH_D great:G_R_EY_T heart:HH_AA_R_T heard:HH_ER_D hear:HH_IY_R here:HH_IY_R year:Y_IY_R years:Y_IY_R_Z near:N_IY_R dear:D_IY_R fear:F_IY_R bear:B_EH_R wear:W_EH_R world:W_ER_L_D word:W_ER_D words:W_ER_D_Z work:W_ER_K
water:W_AO_T_ER want:W_AA_N_T wanted:W_AA_N_T_IH_D watch:W_AA_CH war:W_AO_R warm:W_AO_R_M door:D_AO_R floor:F_L_AO_R poor:P_AO_R blood:B_L_AH_D flood:F_L_AH_D food:F_UW_D moon:M_UW_N soon:S_UW_N
beautiful:B_Y_UW_T_IH_F_AH_L busy:B_IH_Z_IY business:B_IH_Z_N_IH_S sure:SH_UH_R sugar:SH_UH_G_ER woman:W_UH_M_AH_N women:W_IH_M_IH_N child:CH_AY_L_D children:CH_IH_L_D_R_AH_N mother:M_AH_DH_ER father:F_AA_DH_ER brother:B_R_AH_DH_ER other:AH_DH_ER another:AH_N_AH_DH_ER together:T_AH_G_EH_DH_ER nothing:N_AH_TH_IH_NG something:S_AH_M_TH_IH_NG
move:M_UW_V prove:P_R_UW_V lose:L_UW_Z shoe:SH_UW put:P_UH_T push:P_UH_SH pull:P_UH_L full:F_UH_L enough:IH_N_AH_F laugh:L_AE_F rough:R_AH_F tough:T_AH_F night:N_AY_T tonight:T_AH_N_AY_T light:L_AY_T right:R_AY_T
said:S_EH_D bread:B_R_EH_D dead:D_EH_D head:HH_EH_D ready:R_EH_D_IY already:AO_L_R_EH_D_IY dream:D_R_IY_M really:R_IY_L_IY idea:AY_D_IY_AH real:R_IY_L science:S_AY_AH_N_S machine:M_AH_SH_IY_N
only:OW_N_L_IY most:M_OW_S_T both:B_OW_TH go:G_OW going:G_OW_IH_NG no:N_OW so:S_OW oh:OW okay:OW_K_EY ok:OW_K_EY yes:Y_EH_S yeah:Y_EH hour:AW_ER our:AW_ER sword:S_AO_R_D island:AY_L_AH_N_D listen:L_IH_S_AH_N
answer:AE_N_S_ER question:K_W_EH_S_CH_AH_N minute:M_IH_N_IH_T second:S_EH_K_AH_N_D seconds:S_EH_K_AH_N_D_Z promise:P_R_AA_M_IH_S believe:B_IH_L_IY_V believed:B_IH_L_IY_V_D remember:R_IH_M_EH_M_B_ER
station:S_T_EY_SH_AH_N train:T_R_EY_N letter:L_EH_T_ER festival:F_EH_S_T_IH_V_AH_L evening:IY_V_N_IH_NG sorry:S_AA_R_IY thank:TH_AE_NG_K thanks:TH_AE_NG_K_S please:P_L_IY_Z welcome:W_EH_L_K_AH_M
robot:R_OW_B_AA_T hero:HH_IY_R_OW magic:M_AE_JH_IH_K engine:EH_N_JH_IH_N lion:L_AY_AH_N tea:T_IY coffee:K_AO_F_IY ice:AY_S phone:F_OW_N open:OW_P_AH_N opened:OW_P_AH_N_D happen:HH_AE_P_AH_N happened:HH_AE_P_AH_N_D
river:R_IH_V_ER city:S_IH_T_IY given:G_IH_V_AH_N living:L_IH_V_IH_NG visit:V_IH_Z_IH_T finish:F_IH_N_IH_SH finished:F_IH_N_IH_SH_T spirit:S_P_IH_R_IH_T body:B_AA_D_IY story:S_T_AO_R_IY photo:F_OW_T_OW zero:Z_IH_R_OW three:TH_R_IY four:F_AO_R five:F_AY_V six:S_IH_K_S seven:S_EH_V_AH_N eight:EY_T nine:N_AY_N ten:T_EH_N eleven:IH_L_EH_V_AH_N twelve:T_W_EH_L_V thirteen:TH_ER_T_IY_N fifteen:F_IH_F_T_IY_N twenty:T_W_EH_N_T_IY thirty:TH_ER_D_IY forty:F_AO_R_T_IY fifty:F_IH_F_T_IY hundred:HH_AH_N_D_R_IH_D thousand:TH_AW_Z_AH_N_D million:M_IH_L_Y_AH_N
";

/// `left[letters]right=sounds`, tried in order. In the contexts: # vowels, : any consonants, ^ one consonant, . a voiced
/// one, + a front vowel, % a suffix (er e es ed ing ely), & a hissing sound, @ after which "u" is oo, space = end of word.
const RULES: &str = "
[a] =AH| [ar]o=AH R|[ar]#=EH R|^[as]#=EY S|[a]wa=AH|[aw]=AO| :[any]=EH N IY|[a]^+#=EY|#:[ally]=AH L IY| [al]#=AH L|#:[ag]e=IH JH|[a]^+:#=AE| :[a]^+ =EY|[a]^%=EY| [arr]=AH R|[arr]=AE R| :[ar] =AA R|#:[ar] =ER|[ar]=AA R|[air]=EH R|[ai]=EY|[ay]=EY|[augh]=AO|[au]=AO|#:[al] =AH L|#:[als] =AH L Z|[alk]=AO K|[al]^=AO L| :[able]=EY B AH L|[able]=AH B AH L|[ang]+=EY N JH|[a]=AE
 [be]^#=B IH| [bus]#=B IH Z|[buil]=B IH L|[bb]=B|m[b] =|m[b]s=|[b]=B
 [ch]^=K|^e[ch]=K|[ch]=CH| s[ci]#=S AY|[ci]a=SH|[ci]o=SH|[ci]en=SH|[cc]+=K S|[cc]=K|[c]+=S|[ck]=K|[c]=K
#:[ded] =D IH D|.e[d] =D|#:^e[d] =T| [de]^#=D IH|[du]a=JH UW|[dge]=JH|[dg]=JH|[dd]=D|[d]=D
#:[e] =|':^[e] =| :[e] =IY|#[ed] =D|#:[e]d =|[ev]er=EH V|[e]^%=IY|[eri]#=IY R IY|[eri]=EH R IH|#:[er]#=ER|[er]#=EH R|[er]=ER|#:[e]w=|@[ew]=UW|[ew]=Y UW|[e]o=IY|#:&[es] =IH Z|#:[e]s =|#:[ely] =L IY|#:[ement]=M AH N T|[eful]=F AH L|[ee]=IY|[earn]=ER N| [ear]^=ER|[ead]=EH D|#:[ea] =IY AH|[ea]su=EH|[ear] =IY R|[ea]=IY|[eigh]=EY|[ei]=IY|[ey]=IY|[eu]=Y UW|[e]=EH
[ful]=F AH L|[ff]=F|[f]=F
[giv]=G IH V| [g]i^=G|[ge]t=G EH|[gg]=G| b#[g]=G|[g]+=JH|#[gh]=|[gh]=G|[gn] =N| [gn]=N|[g]=G
[h]#=HH|[h]=
 [in]=IH N| [i] =AY|[ind] =AY N D|[ind]s =AY N D|[ind]ing=AY N D|[ier]=IY ER|#:r[ied] =IY D|[ied] =AY D|[ies] =IY Z|[ien]=IY AH N|[ie]t=AY AH| :[i]%=AY|[i]%=IY|[ie]=IY|[i]^+:#=IH|[ir]#=AY R|[iz]%=AY Z|[is]%=AY Z|[i]d%=AY|+^[i]^+=IH|[i]t%=AY|#:^[i]^+=IH|[i]^+=AY|[ir]=ER|[igh]=AY|[ild]=AY L D|[ign] =AY N|[ign]^=AY N|[ign]%=AY N|[ique]=IY K|[i]=IH
[j]=JH
 [k]n=|[k]=K
[lo]c#=L OW|l[l]=|#:^[l]%=AH L|[l]=L
[mm]=M|[m]=M
e[ng]+=N JH|[ng]r=NG G|[ng]#=NG G|[ngl]%=NG G AH L|[ng]=NG|[nk]=NG K|[nn]=N|[n]=N
[orough]=ER OW|#:[or] =ER|#:[ors] =ER Z|[or]=AO R|[ow]n=AW|[ow]d=AW|[ow]=OW|[ov]=AH V|[o]^%=OW|[o]^en=OW|[o]^i#=OW|[ol]d=OW L|[ought]=AO T|[ough]=AH F| [ou]=AW|h[ou]s#=AW|[ous]=AH S|[our]=AO R|[ould]=UH D|^[ou]^l=AH|[oup]=UW P|[ou]=AW|[oy]=OY|[oing]=OW IH NG|[oi]=OY|[oor]=AO R|[ook]=UH K|[ood]=UH D|[oo]=UW|[o]e=OW|[o] =OW|[oa]=OW|c[o]n=AA|[o]ng=AO| :^[o]n=AH|i[on]=AH N|#:[on] =AH N|#^[on]=AH N|[o]st =OW|[of]^=AO F|[other]=AH DH ER|[oss] =AO S|#:^[om]=AH M|[o]=AA
[ph]=F|[pow]=P AW|[pp]=P| [ps]=S|[p]=P
[quar]=K W AO R|[qu]=K W|[q]=K
 [re]^#=R IY|[rr]=R|[rh]=R|[r]=R
[sh]=SH|#[sion]=ZH AH N|[some]=S AH M|#[sur]#=ZH ER|[sur]#=SH ER|#[su]#=ZH UW|#[ssu]#=SH UW|#[sed] =Z D|#[s]#=Z|^[sion]=SH AH N|[ss]=S|.[s] =Z|#:.e[s] =Z|#:^##[s] =Z|#:^#[s] =S|u[s] =S| :#[s] =Z| [sch]=S K|[sc]+=S|#[sm]=Z AH M|[stle]=S AH L|[s]=S
[ther]=DH ER|[th]=TH|#:[ted] =T IH D|s[ti]#n=CH|[ti]o=SH|[ti]a=SH|[tien]=SH AH N|[tur]#=CH ER|[ture] =CH ER|[tu]a=CH UW|[tch]=CH|[tt]=T|[t]=T
 [un]i=Y UW N| [un]=AH N|@[ur]#=UH R|[ur]#=Y UH R|[ur]=ER|[u]^ =AH|[u]^^=AH|[uy]=AY| g[u]#=|g[u]%=|g[u]#=W|#n[u]=Y UW|@[u]=UW|[u]=Y UW
[v]=V
[wa]s=W AA|[wa]t=W AA|[whol]=HH OW L|[who]=HH UW|[wh]=W|[war]=W AO R|[wor]^=W ER|[wr]=R|[w] =|[w]=W
 [x]=Z|[x]=K S
 [y]=Y|#:^[y] =IY|#:^[y]i=IY| :[y] =AY| :[y]#=AY| :[y]^+:#=IH| :[y]^#=AY|[y]=IH
[zz]=Z|[z]=Z
";

fn vowel(c: u8) -> bool { b"aeiouy".contains(&c) }
fn consonant(c: u8) -> bool { c.is_ascii_lowercase() && !vowel(c) }

/// Does the text before (or after) a place fit a context? `text` is walked away from the place.
fn fits(pattern: &[u8], text: &[u8], back: bool) -> bool {
    let Some((&p, rest)) = pattern.split_first() else { return true };
    let one = |n: usize| text.len() >= n && fits(rest, &text[n..], back);
    let c = text.first().copied().unwrap_or(b' ');
    match p {
        b' ' => !c.is_ascii_lowercase() && c != b'\'' && one(text.len().min(1)),
        b'#' => { let n = text.iter().take_while(|c| vowel(**c)).count(); (1..=n).rev().any(one) }
        b':' => { let n = text.iter().take_while(|c| consonant(**c)).count(); (0..=n).rev().any(one) }
        b'^' => consonant(c) && one(1),
        b'.' => b"bdvgjlmnrwz".contains(&c) && one(1),
        b'+' => b"eiy".contains(&c) && one(1),
        b'&' => {
            let two: &[u8] = if text.len() > 1 { &text[..2] } else { b"" };
            if back && (two == b"hc" || two == b"hs") { one(2) } else { b"scgzxj".contains(&c) && one(1) }
        }
        b'@' => {
            let two: &[u8] = if text.len() > 1 { &text[..2] } else { b"" };
            if two == b"ht" || two == b"hc" || two == b"hs" { one(2) } else { b"tsrdlznj".contains(&c) && one(1) }
        }
        b'%' => [&b"er"[..], b"es", b"ed", b"ing", b"ely", b"e"].iter().any(|s| text.starts_with(s) && !text.get(s.len()).is_some_and(|c| c.is_ascii_lowercase())),
        p => c == p && one(1),
    }
}

/// The sounds of one lower-case word.
pub fn sounds(word: &str) -> Vec<&'static str> {
    if let Some(s) = WORDS.split_whitespace().find_map(|w| w.split_once(':').filter(|w| w.0 == word)) {
        return s.1.split('_').collect();
    }
    let w: Vec<u8> = word.bytes().filter(|c| c.is_ascii_lowercase() || *c == b'\'').collect();
    let mut out = vec![];
    let mut i = 0;
    'next: while i < w.len() {
        let before: Vec<u8> = w[..i].iter().rev().copied().collect();
        for rule in RULES.trim_start_matches('\n').split(['|', '\n']) {
            let Some((left, rest)) = rule.split_once('[') else { continue };
            let Some((letters, rest)) = rest.split_once(']') else { continue };
            let Some((right, say)) = rest.split_once('=') else { continue };
            if !w[i..].starts_with(letters.as_bytes()) { continue }
            let l: Vec<u8> = left.bytes().rev().collect();
            if fits(&l, &before, true) && fits(right.as_bytes(), &w[i + letters.len()..], false) {
                out.extend(say.split_whitespace());
                i += letters.len();
                continue 'next;
            }
        }
        i += 1;
    }
    out
}

/// A number in words.
pub fn number(n: u64) -> String {
    const ONES: [&str; 20] = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen"];
    const TENS: [&str; 10] = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
    let and = |head: String, rest: u64| if rest == 0 { head } else { format!("{head} {}", number(rest)) };
    match n {
        0..=19 => ONES[n as usize].into(),
        20..=99 => and(TENS[(n / 10) as usize].into(), n % 10),
        100..=999 => and(format!("{} hundred", ONES[(n / 100) as usize]), n % 100),
        1000..=999_999 => and(format!("{} thousand", number(n / 1000)), n % 1000),
        1_000_000..=999_999_999 => and(format!("{} million", number(n / 1_000_000)), n % 1_000_000),
        _ => and(format!("{} billion", number((n / 1_000_000_000).min(999_999))), n % 1_000_000_000),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn words_sound_right() {
        let wrong: Vec<String> = [
            ("cat", "K AE T"), ("make", "M EY K"), ("station", "S T EY SH AH N"), ("river", "R IH V ER"), ("think", "TH IH NG K"), ("sheep", "SH IY P"), ("knight", "N AY T"),
            ("window", "W IH N D OW"), ("boat", "B OW T"), ("quick", "K W IH K"), ("jumped", "JH AH M P T"), ("wished", "W IH SH T"), ("village", "V IH L IH JH"), ("photo", "F OW T OW"), ("lamb", "L AE M"),
        ].iter().filter(|(w, s)| sounds(w).join(" ") != *s).map(|(w, s)| format!("{w}: {} not {s}", sounds(w).join(" "))).collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
        assert_eq!(number(1984), "one thousand nine hundred eighty four");
        for w in ["zzz", "'", "xylophone", "rhythm", "aaaa", "queue"] { sounds(w); }
    }
}
