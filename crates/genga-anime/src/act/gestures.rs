//! The library of gestures.

/// Who moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// arms, spine and head on top of what the body does: works while walking and sitting
    Upper,
    /// everything, standing
    Body,
    /// everything, and it goes on until it is stopped; times are beats
    Dance,
}
pub struct Gesture {
    pub name: &'static str,
    pub about: &'static str,
    pub part: Part,
    /// see [`score`](super::score)
    pub keys: &'static str,
}
use Part::*;
const fn g(name: &'static str, about: &'static str, part: Part, keys: &'static str) -> Gesture {
    Gesture { name, about, part, keys }
}
pub const GESTURES: &[Gesture] = &[
    g("wave", "hello or goodbye", Upper, ".34> ra:76,22,86,100 rh:open rs:8,0 sp:0,3,0 hd:0,-6,0 ; [ .17~ ra:78,22,86,72 rw:0,-8 ; .17~ ra:76,22,86,112 rw:0,10 ]x3 ; .4~ ."),
    g("wave_big", "over here", Upper, ".36^ ra:150,10,30,24 rh:open rs:18,0 sp:-3,6,0 hd:-6,-4,0 ; [ .24~ ra:120,10,30,30 sp:-3,-3,0 ; .24~ ra:166,8,30,12 sp:-3,8,0 ]x3 ; .42~ ."),
    g("nod", "yes", Upper, ".1~ hd:-4,0,0 ; .14> hd:17,0,0 sp:2,0,0 ; .16~ hd:-1,0,0 ; .14~ hd:11,0,0 ; .22~ ."),
    g("nod_once", "understood", Upper, ".1~ hd:-3,0,0 ; .16> hd:19,0,0 sp:3,0,0 ; .14= ; .3~ ."),
    g("shake_head", "no", Upper, ".16~ hd:4,0,22 sp:0,0,3 ; [ .2~ hd:4,0,-22 sp:0,0,-3 ; .2~ hd:4,0,20 sp:0,0,3 ]x2 ; .26~ ."),
    g("tilt_head", "is that so?", Upper, ".28> hd:-2,17,5 sp:0,3,0 ; .8= ; .34~ ."),
    g("shrug", "no idea", Upper, ".12~ as:-3,0 ; .24> as:24,4 aa:20,18,46,94,84 aw:-18 ah:open sp:-2,0,0 hd:-3,12,0 ; .55= ; .4~ ."),
    g("point", "there!", Upper, ".14~ ra:20,-6,0,96 rh:fist sp:0,0,-8 ; .16> ra:14,86,0,3 rh:point rs:3,14 sp:2,0,12 hd:0,0,-8 ; .9= ; .4~ ."),
    g("point_up", "one thing", Upper, ".3^ ra>ear+.55,.75,.55@u/if/dof rh:point rs:4,4 hd:-4,-4,0 ; .16~ rw:14 ; .16~ rw:0 ; .5= ; .4~ ."),
    g("clap", "applause", Upper, ".3~ aa>chest+.42,.85,.1@ffu/i/do ah:flat as:3,6 ; [ .1< aa>chest+.02,.85,.1@ffu/i/do sp:2,0,0 ; .15~ aa>chest+.36,.85,.12@ffu/i/do sp:0,0,0 ]x6 ; .38~ ."),
    g("clap_slow", "slow applause", Upper, ".4~ aa>chest+.5,.85,.1@ffu/i/do ah:flat as:2,6 ; [ .14< aa>chest+.02,.85,.1@ffu/i/do ; .5~ aa>chest+.45,.85,.12@ffu/i/do ]x4 ; .45~ ."),
    g("bow", "a greeting", Body, ".42~ mv:0,-.12,-.01 hi:30,0,0 sp:16,0,0 hd:10,0,0 aa:3,24,0,6 ah:flat ; .5= ; .5~ ."),
    g("bow_deep", "thank you, or sorry", Body, ".5~ mv:0,-.24,-.03 hi:62,0,0 sp:26,0,0 hd:14,0,0 aa:3,34,0,8 ah:flat ; 1.1= ; .65~ ."),
    g("namaste", "palms together, a small bow", Upper, ".36> aa>chest+.02,.42,.0@uuf/i/do ah:flat as:2,6 ; .1= ; .34~ sp:13,0,0 hd:14,0,0 ; .45= ; .32~ sp:0,0,0 hd:0,0,0 ; .42~ ."),
    g("salute", "yes, sir", Upper, ".22> ra>>temple+.1,.08,0@iiuf/d/ouf rh:flat rs:8,0 sp:-4,0,0 ; .8= ; .24> ."),
    g("think", "hand at the chin", Upper, ".42~ ra>chin+.02,.12,-.12@uui/b/di rh:hold la>xelbow+.0,.22,-.2@iiu/u/do lh:relaxed rs:3,8 sp:3,-3,3 hd:4,6,-7 ; .9= ; .5~ hd:-5,8,9 ; .9= ; .5~ ."),
    g("scratch_head", "puzzled", Upper, ".36> ra>nape+.4,.0,.3@iub/if/ou rh:claw rs:14,0 sp:0,-4,0 hd:3,10,6 ; [ .11~ ra>nape+.4,.0,.16@iub/if/ou ; .11~ ra>nape+.4,.0,.36@iub/if/ou ]x4 ; .42~ ."),
    g("facepalm", "oh no", Upper, ".16~ hd:-5,0,0 ra:20,30,0,90 rh:open ; .2> ra>nose+.05,.12,.12@uui/b/dof rs:7,8 sp:8,0,0 hd:17,-6,4 ; .5= ; [ .3~ hd:15,-4,9 ; .3~ hd:17,-7,-3 ]x1 ; .4= ; .5~ ."),
    g("laugh", "ha ha ha", Upper, ".26> hd:-15,3,0 sp:-7,0,0 as:9,0 ra>belly+.05,.14,.1@iid/b/ob rh:open ; [ .09~ sp:1,0,0 as:13,0 hd:-9,3,0 ; .1~ sp:-5,0,0 as:6,0 hd:-14,2,0 ]x7 ; .5~ ."),
    g("giggle", "behind the hand", Upper, ".3~ ra>mouth+.05,.2,.0@iiu/b/do rh:flat rs:7,6 sp:6,-3,0 hd:8,7,-5 ; [ .08~ sp:9,-3,0 as:9,4 ; .09~ sp:6,-3,0 as:4,4 ]x6 ; .42~ ."),
    g("cry", "sobbing", Upper, ".5~ aa>>eyes+.32,.12,-.02@uui/b/do ah:fist as:14,10 sp:16,0,0 hd:22,0,0 ; [ .12> sp:11,0,0 as:20,8 hd:19,0,0 ; .34~ sp:17,0,0 as:12,10 hd:24,0,0 ]x4 ; .6~ ."),
    g("sigh", "out of breath, out of hope", Upper, ".6~ sp:-6,0,0 as:9,0 hd:-6,0,0 ; .75~ sp:11,0,0 as:-7,4 hd:14,0,0 ; .4= ; .6~ ."),
    g("cheer", "hooray", Body, ".2~ mv:0,-.04,-.16 hi:14,0,0 sp:12,0,0 hd:4,0,0 aa:20,20,0,100 ah:fist ; .22> mv:0,0,.03 hi:-3,0,0 sp:-9,0,0 hd:-13,0,0 af:.09,0,12,14 aa:156,6,10,22 ah:open as:18,0 ; [ .16~ mv:0,0,-.05 aa:140,8,10,46 af:.09,0,12,0 ; .16~ mv:0,0,.03 aa:160,6,10,14 af:.09,0,12,14 ]x3 ; .5~ ."),
    g("fist_pump", "yes!", Body, ".2~ mv:0,0,-.02 ra:30,60,0,60 rh:fist sp:-3,0,8 ; .16> mv:0,0,-.1 hi:8,0,-8 sp:7,0,-14 hd:4,0,18 rf:.1,.04,14,0 lf:.12,-.05,20,0 ra:16,20,0,122,0 rs:6,0 la:20,10,0,70 lh:fist ; .5= ; .5~ ."),
    g("thumbs_up", "well done", Upper, ".3^ ra:22,48,0,72,0 rh:thumb rs:3,6 sp:-2,0,0 hd:-3,6,0 ; .8= ; .4~ ."),
    g("ok", "all right", Upper, ".3^ ra>shoulder+.5,.7,.35@uuo/f/do rh:ok rs:3,3 hd:0,6,0 ; .8= ; .4~ ."),
    g("peace", "V sign", Upper, ".28^ ra>temple+.5,.45,-.05@uui/f/do rh:peace rs:7,4 hd:-3,11,4 sp:0,-4,0 ; .9= ; .4~ ."),
    g("come_here", "beckoning", Upper, ".34~ ra:18,58,20,42,70 rh:open rs:2,8 sp:2,0,6 ; [ .16~ ra:18,58,20,72,70 rw:42 rh:relaxed ; .18~ ra:18,58,20,42,70 rw:0 rh:open ]x3 ; .4~ ."),
    g("stop", "halt", Upper, ".22> ra:16,84,0,10 rw:-78 rh:flat rs:2,10 sp:-2,0,10 hd:0,0,-6 ; .9= ; .4~ ."),
    g("shoo", "go away", Upper, ".26~ ra:20,54,0,60 rh:relaxed rw:40 ; [ .12> ra:24,66,0,34 rw:-24 ; .16~ ra:20,54,0,60 rw:40 ]x3 ; .4~ ."),
    g("whisper", "a secret", Upper, ".4~ ra>mouth+.55,.18,.05@uuf/i/dof rh:flat rs:6,8 sp:6,-5,6 hd:0,-6,10 ; 1.4= ; .45~ ."),
    g("quiet", "shh", Upper, ".26> ra>>mouth+-.02,.06,.12@uui/i/do rh:point rs:5,6 sp:4,0,0 hd:3,-5,0 ; .9= ; .4~ ."),
    g("look_around", "searching", Upper, ".5~ hd:0,0,46 sp:0,0,14 ; .45= ; .75~ hd:-3,0,-46 sp:0,0,-14 ; .45= ; .5~ ."),
    g("sneeze", "a-choo", Upper, ".5~ sp:-9,0,0 hd:-17,0,0 as:10,0 ra>mouth+.1,.5,-.1@iiu/b/do rh:open ; .2= ; .09< sp:22,0,0 hd:26,0,0 ra>mouth+.05,.1,.02@iiu/b/do as:14,6 ; .25= ; .5~ ."),
    g("yawn", "tired", Upper, ".7~ sp:-11,-4,0 hd:-15,7,0 ra>mouth+.05,.28,.0@iiu/b/dof rh:open rs:8,0 ; .9= ; .7~ ."),
    g("stretch", "after a long day", Body, ".7~ aa:172,6,30,8 aw:-30 ah:flat as:24,0 sp:-9,0,0 hd:-9,0,0 mv:0,0,.04 af:0,0,6,22 ; .5~ sp:-8,12,0 ; .5~ sp:-8,-12,0 ; .4~ sp:-6,0,0 ; .7~ ."),
    g("check_watch", "late?", Upper, ".34> la>chest+-.1,1.05,.1@iiu/b/do lh:fist sp:3,0,0 hd:16,-3,4 ls:3,8 ; .8= ; .4~ ."),
    g("stomp", "furious", Body, ".22~ rl:62,6,0,84 mv:-.03,0,-.01 aa:20,16,-10,70 ah:fist as:12,0 hd:-6,0,0 sp:-3,0,0 ; .1< mv:0,.02,-.08 hi:8,0,0 sp:12,0,0 hd:-4,0,0 rf:.05,.05,12,0 aa:22,-14,-14,24 ; .5= ; .45~ ."),
    // work, until told to stop
    g("type", "at a keyboard", Upper, ".4~ aa>belly+.28,1.2,.12@ffi/d/ob ah:hold as:2,6 sp:6,0,0 hd:7,0,0 ; [ .09~ rw:-9 lw:4 rh:hold ; .1~ rw:5 lw:-9 rh:pinch lh:hold ; .08~ rw:-6 lw:6 rh:hold lh:pinch ; .13~ rw:4 lw:-5 lh:hold ]x6 ; .5~ ."),
    g("write", "with a pen", Upper, ".4~ ra>belly+.4,1.1,.1@ffi/d/ob rh:pinch la>belly+.45,.9,.05@ffi/d/ob lh:flat sp:12,-3,0 hd:18,-4,0 ; [ .14~ ra>belly+.32,1.14,.1@ffi/d/ob rw:6 ; .12~ ra>belly+.3,1.06,.1@ffi/d/ob rw:-5 ; .16~ ra>belly+.16,1.12,.1@ffi/d/ob rw:5 ; .3~ ra>belly+.4,1.08,.14@ffi/d/ob rw:0 ]x4 ; .5~ ."),
    g("drink", "from a cup", Upper, ".55~ ra>mouth+.32,.34,-.1@iiu/b/do rh:hold rs:4,6 hd:0,0,0 ; .3~ hd:-13,0,0 sp:-5,0,0 rw:10 ; .8= ; .3~ hd:0,0,0 sp:0,0,0 rw:0 ; .55~ ra:14,34,0,78 ; .4~ ."),
    g("eat", "with a spoon", Upper, "[ .45~ ra>belly+.35,1.0,.1@ffi/d/ob rh:pinch sp:9,0,0 hd:12,0,0 ; .5~ ra>mouth+.45,.42,-.2@iiu/bd/do hd:4,0,0 ; .25= ; ]x3 ; .5~ ."),
    g("phone", "talks on the phone", Upper, ".5~ ra>ear+.1,.02,-.12@uuf/i/do rh:phone rs:4,2 hd:3,-7,4 ; 2.5= ; .5~ ."),
    g("texting", "types on the phone", Upper, ".45~ ra>chest+.05,.95,-.35@uuf/b/do rh:phone sp:7,0,0 hd:21,0,0 ; 2.2= ; .5~ ."),
    g("read", "a book", Upper, ".5~ aa>chest+.42,.85,-.35@ffu/iu/do ah:hold as:1,6 sp:6,0,0 hd:20,0,0 ; 1.4~ hd:21,0,-7 ; .5~ hd:20,0,7 ; 1.4~ hd:21,0,-7 ; .5~ ."),
    // talking hands, used by act.say
    g("talk_open", "a hand opens", Upper, ".24~ ra:14,38,14,70,40 rh:open rs:1,4 ; .16> ra:18,46,18,56,66 ; .3= ; .4~ ."),
    g("talk_beat", "a small stress", Upper, ".2~ ra:13,34,6,84,20 rh:relaxed ; .12> ra:14,40,6,68,24 rw:8 ; .2= ; .36~ ."),
    g("talk_both", "both hands open", Upper, ".26~ aa:14,34,16,74,40 ah:open as:1,4 ; .18> aa:22,42,24,60,68 ; .35= ; .44~ ."),
    g("talk_self", "me", Upper, ".28~ ra>heart+0,.2,0@iiu/b/do rh:flat rs:2,4 ; .35= ; .4~ ."),
    g("talk_chop", "exactly this", Upper, ".2~ ra:16,42,0,88,-10 rh:flat ; .1< ra:16,48,0,58,-10 ; .16~ ra:16,42,0,78,-10 ; .1< ra:16,48,0,56,-10 ; .2= ; .4~ ."),
    g("talk_away", "never mind", Upper, ".22~ ra:18,44,0,86,20 rh:relaxed ; .2> ra:38,36,30,50,60 rw:-20 rh:open hd:0,4,5 ; .25= ; .42~ ."),
    // fights
    g("punch", "a straight right", Body, ".2~ mv:0,-.03,-.1 hi:6,0,-32 sp:8,0,-8 hd:-6,0,34 lf:.02,.18,8,0 rf:.04,-.2,50,14 la:18,50,0,96 ra>chin+.4,.3,-.4@uuf/i/do ah:fist as:9,6 ; .1< mv:0,.14,-.14 hi:10,0,26 sp:6,0,28 hd:0,0,-46 rf:.03,-.22,46,34 ra:8,88,0,2,-70 la>chin+.3,.35,-.3@uuf/i/do rs:6,22 ; .12= ; .2~ mv:0,0,-.1 hi:6,0,-30 sp:8,0,4 hd:-6,0,24 rf:.04,-.2,50,14 ra>chin+.25,.5,-.25@uuf/i/do ; .4~ ."),
    g("combo", "left, right, uppercut", Body, ".2~ mv:0,-.02,-.1 hi:6,0,-30 sp:8,0,2 hd:-6,0,26 lf:.02,.2,8,0 rf:.04,-.2,50,14 aa>chin+.28,.45,-.28@uuf/i/do ah:fist as:9,6 ; .09< hi:8,0,-42 sp:6,0,-16 hd:-4,0,50 mv:0,.08,-.12 la:10,88,0,2,-70 ; .1~ la>chin+.28,.45,-.28@uuf/i/do hi:6,0,-20 sp:8,0,0 hd:-6,0,16 ; .1< mv:0,.14,-.14 hi:10,0,26 sp:6,0,28 hd:0,0,-46 rf:.04,-.2,46,34 ra:8,88,0,2,-70 ; .16~ mv:0,.04,-.24 hi:16,0,-16 sp:14,0,-10 hd:-14,0,18 ra:14,20,0,96 ; .11< mv:0,.1,.02 hi:-6,0,28 sp:-13,0,26 hd:-12,0,-44 ra:26,128,0,74,-10 rf:.04,-.2,30,44 ; .2= ; .5~ ."),
    g("kick", "a high side kick", Body, ".22~ mv:.05,-.02,-.08 hi:6,0,-14 sp:8,0,0 hd:-4,0,10 lf:.02,.04,30,0 rf:.06,-.2,40,26 aa>chin+.3,.5,-.35@uuf/i/do ah:fist ; .12~ mv:.09,-.02,-.04 hi:-2,12,34 sp:4,-6,-18 rl:74,34,0,112 lf:.0,.04,44,0 ; .09< mv:.12,-.02,-.02 hi:-8,28,58 sp:4,-10,-30 hd:0,-6,-30 lf:.0,.04,54,0 rl:62,50,-10,4 rt:16 ra:34,-22,0,46 ; .1= ; .14~ rl:70,30,0,104 hi:-2,10,30 sp:4,-6,-16 hd:-2,0,-14 ; .24~ rf:.08,-.1,24,0 lf:.02,.04,24,0 mv:0,0,-.06 hi:4,0,0 sp:6,0,0 hd:-4,0,0 aa>chin+.28,.45,-.28@uuf/i/do ; .4~ ."),
    g("slash", "a cut with the sword", Body, ".28~ mv:0,-.04,-.08 hi:-2,0,-20 sp:-9,0,-6 hd:2,0,20 rf:.04,.2,8,0 lf:.06,-.24,30,20 ra>crown+.05,.1,.55@bbi/ui/of la>crown+.0,.38,.4@bbi/ui/of ah:hold as:20,4 ; .1= ; .1< mv:0,.16,-.28 hi:14,0,26 sp:16,0,26 hd:-14,0,-34 rf:.06,.36,8,0 lf:.08,-.34,26,34 ra>xhip+.3,.55,.1@fid/i/do la>hip+.1,.45,.1@ffd/i/ob as:4,14 ; .5= ; .55~ ."),
    g("block", "forearms up", Body, ".13> mv:0,-.09,-.13 hi:4,0,0 sp:10,0,0 hd:10,0,0 rf:.08,.12,14,0 lf:.1,-.2,30,0 ra>chin+-.12,.85,.05@uui/b/do la>chin+-.12,.7,-.05@uui/b/do ah:fist as:12,14 ; .5= ; .4~ ."),
    g("dodge", "leans out of the way", Body, ".14> mv:.12,-.1,-.14 hi:-10,14,10 sp:-10,10,8 hd:2,-14,-10 rf:.12,.0,20,0 lf:.2,.0,30,0 aa:34,40,0,86 ah:open ; .22= ; .4~ ."),
    g("hit", "takes a blow", Body, ".08> mv:0,-.12,-.08 hi:-12,0,16 sp:-6,0,18 hd:-26,10,22 rf:.08,-.18,20,0 aa:44,28,0,50 ah:open ; .16~ mv:0,-.1,-.12 hi:10,0,8 sp:20,0,6 hd:14,0,0 la>belly+.05,.14,.1@iid/b/ob ; .4= ; .6~ ."),
    // dances: times in beats
    g("sway", "side to side, for slow songs", Dance, "[ 1~ mv:-.07,0,-.02 hi:0,6,-4 sp:0,-8,5 hd:0,-5,0 rf:.02,0,10,0 lf:.05,0,14,10 aa:14,18,0,50 ah:relaxed ; 1~ mv:.07,0,-.02 hi:0,-6,4 sp:0,8,-5 hd:0,5,0 rf:.05,0,14,10 lf:.02,0,10,0 aa:14,10,0,42 ]x8 ; 1~ ."),
    g("bounce", "nods along", Dance, "[ .5~ mv:-.02,0,-.07 hi:5,2,0 sp:7,0,2 hd:12,0,0 af:.05,0,12,0 aa:14,26,0,82 ah:fist ; .5~ mv:-.02,0,-.01 hi:0,2,0 sp:0,0,2 hd:-3,0,0 aa:14,18,0,70 ; .5~ mv:.02,0,-.07 hi:5,-2,0 sp:7,0,-2 hd:12,0,0 aa:14,26,0,82 ; .5~ mv:.02,0,-.01 hi:0,-2,0 sp:0,0,-2 hd:-3,0,0 aa:14,18,0,70 ]x8 ; 1~ ."),
    g("step_touch", "step, clap, step, clap", Dance, "[ 1~ mv:-.2,0,-.04 hi:0,4,0 sp:0,-5,0 hd:0,-4,-8 rf:.24,0,12,0 lf:.02,0,12,16 aa:46,24,20,66 ah:open ; 1~ mv:-.2,0,-.05 rf:.24,0,12,0 lf:-.3,.04,10,24 aa>chest+.02,.85,.25@ffu/i/do ah:flat hd:3,5,-8 ; 1~ mv:.2,0,-.04 hi:0,-4,0 sp:0,5,0 hd:0,4,8 lf:.24,0,12,0 rf:.02,0,12,16 aa:46,24,20,66 ah:open ; 1~ mv:.2,0,-.05 lf:.24,0,12,0 rf:-.3,.04,10,24 aa>chest+.02,.85,.25@ffu/i/do ah:flat hd:3,-5,8 ]x4 ; 1~ ."),
    g("disco", "Saturday night", Dance, "[ .5~ mv:-.1,0,-.05 hi:0,12,8 sp:-4,-16,-6 hd:-9,-9,-22 rf:.1,0,18,0 lf:.18,.02,30,24 ra:148,-4,0,3 rh:point la>hip+.05,.1,.12@if/i/ob lh:hold rs:14,0 ; .5~ mv:-.06,0,-.09 ; .5~ mv:.1,0,-.05 hi:0,-12,-8 sp:8,14,16 hd:8,8,18 lf:.12,0,18,0 rf:.16,.02,30,24 ra:12,66,-30,14 rh:point ; .5~ mv:.06,0,-.09 ]x8 ; 1~ ."),
    g("bollywood", "screw in the bulb, pat the dog", Dance, "[ .5~ mv:-.1,0,-.07 hi:0,13,8 sp:-3,-16,0 hd:-4,-9,-8 rf:.02,0,20,0 lf:.18,.04,34,14 ra:140,12,50,60 rw:-40,0 la:66,20,40,84 lw:-46 ah:open rs:12,0 ; .5~ ra:140,12,50,60 rw:-40,24 mv:-.05,0,-.02 hi:0,5,3 ; .5~ mv:-.1,0,-.07 hi:0,13,8 rw:-40,0 ; .5~ mv:-.03,0,-.02 hi:0,0,0 sp:0,0,0 hd:0,0,0 aa:60,20,40,84 ; .5~ mv:.1,0,-.07 hi:0,-13,-8 sp:-3,16,0 hd:-4,9,8 lf:.02,0,20,0 rf:.18,.04,34,14 la:140,12,50,60 lw:-40,0 ra:66,20,40,84 rw:-46 ls:12,0 rs:0,0 ; .5~ lw:-40,24 mv:.05,0,-.02 hi:0,-5,-3 ; .5~ mv:.1,0,-.07 hi:0,-13,-8 lw:-40,0 ; .5~ mv:.03,0,-.02 hi:0,0,0 sp:0,0,0 hd:0,0,0 aa:60,20,40,84 ]x4 ; 1~ ."),
    g("bhangra", "shoulders and high hands", Dance, "[ .5> mv:-.03,0,-.1 hi:4,3,0 sp:-4,-6,4 hd:-6,0,0 rf:.06,0,20,0 ll:58,16,0,74 aa:146,6,40,38 ah:open as:22,0 ; .5> mv:0,0,-.03 hi:0,0,0 lf:.08,0,20,0 as:4,0 aa:138,10,40,58 ; .5> mv:.03,0,-.1 hi:4,-3,0 sp:-4,6,-4 lf:.06,0,20,0 rl:58,16,0,74 aa:146,6,40,38 as:22,0 ; .5> mv:0,0,-.03 hi:0,0,0 rf:.08,0,20,0 as:4,0 aa:138,10,40,58 ]x8 ; 1~ ."),
    g("idol", "on stage", Dance, "[ .5> mv:-.07,0,-.03 hi:0,8,0 sp:0,-10,6 hd:0,8,0 rf:0,0,8,0 lf:.06,.03,16,18 ra>temple+.5,.45,-.05@uui/f/do rh:peace la>hip+.05,.1,.12@if/i/ob lh:hold ; .5~ mv:-.05,0,-.06 ; .5> mv:.07,0,-.03 hi:0,-8,0 sp:0,10,-6 hd:0,-8,0 lf:0,0,8,0 rf:.06,.03,16,18 la>temple+.5,.45,-.05@uui/f/do lh:peace ra>hip+.05,.1,.12@if/i/ob rh:hold ; .5~ mv:.05,0,-.06 ; .5> mv:0,.02,-.03 hi:0,0,0 sp:-4,0,0 hd:-4,0,0 af:.02,0,6,0 aa>>chest+-.02,.8,.3@iiu/f/do ah:hold ; .5~ hd:-3,9,0 ; .5> aa:128,22,30,30 ah:open mv:0,0,.0 af:.06,0,10,12 ; .5~ aa:140,14,30,20 ]x4 ; 1~ ."),
    g("robot", "like a machine", Dance, "[ .25> ra:80,6,0,90 la:16,40,0,90 ah:flat hd:0,0,30 sp:0,0,0 ; .75= ; .25> ra:80,6,90,90 hd:0,0,-30 ; .75= ; .25> sp:0,0,-24 hi:0,0,0 la:80,6,0,90 ra:16,40,0,90 hd:0,0,0 ; .75= ; .25> la:80,6,90,90 sp:0,0,24 hd:0,16,0 ; .75= ]x4 ; 1~ ."),
    g("twist", "from the hips", Dance, "[ .5~ mv:-.03,0,-.13 hi:4,2,28 sp:-2,-2,-38 hd:0,0,12 af:.03,0,10,14 aa:18,40,0,80 ah:fist rs:0,10 ls:0,-8 ; .5~ mv:.03,0,-.13 hi:4,-2,-28 sp:-2,2,38 hd:0,0,-12 rs:0,-8 ls:0,10 ]x8 ; 1~ ."),
];
pub fn gesture(name: &str) -> genga_core::Result<&'static Gesture> {
    let n = name.to_lowercase().replace([' ', '-'], "_");
    let n = match &*n { "hello" | "hi" | "bye" => "wave", "yes" => "nod", "no" => "shake_head", "applaud" => "clap", "beckon" => "come_here", "typing" => "type", "drinking" => "drink", "dance" => "step_touch", n => n };
    GESTURES.iter().find(|g| g.name == n).ok_or_else(|| genga_core::Error::not_found("gesture", name, GESTURES.iter().map(|g| g.name)))
}
